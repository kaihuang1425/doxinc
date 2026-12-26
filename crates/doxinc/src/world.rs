//! The symbol graph over all files: ids, groups, sections and name lookup.

use crate::config::Config;
use crate::md5;
use crate::model::*;
use crate::preproc::fold;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Doxygen's file-name escaping (CASE_SENSE_NAMES=SYSTEM).
pub fn escape_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for c in s.chars() {
        let special = match c {
            '_' => "__",
            ':' => "_1",
            '/' => "_2",
            '<' => "_3",
            '>' => "_4",
            '*' => "_5",
            '&' => "_6",
            '|' => "_7",
            '.' => "_8",
            '!' => "_9",
            ',' => "_00",
            ' ' => "_01",
            '{' => "_02",
            '}' => "_03",
            '?' => "_04",
            '^' => "_05",
            '%' => "_06",
            '(' => "_07",
            ')' => "_08",
            '+' => "_09",
            '=' => "_0a",
            '$' => "_0b",
            '\\' => "_0c",
            '@' => "_0d",
            ']' => "_0e",
            '[' => "_0f",
            '#' => "_0g",
            '"' => "_0h",
            '~' => "_0i",
            '\'' => "_0j",
            ';' => "_0k",
            '`' => "_0l",
            _ => "",
        };
        if !special.is_empty() {
            out.push_str(special);
        } else if !c.is_ascii() {
            for b in c.to_string().bytes() {
                out.push_str(&format!("_x{b:02x}"));
            }
        } else if c.is_ascii_uppercase() && cfg!(any(windows, target_os = "macos")) {
            out.push('_');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

pub struct FileNode<'a> {
    pub facts: &'a FileFacts,
    pub refid: String,
    pub base: String,
    /// (text, local, input file)
    pub includes: Vec<(String, bool, Option<usize>)>,
    pub included_by: Vec<(usize, bool)>,
}

/// A member placed in the graph.
pub struct MemberNode<'a> {
    pub m: &'a Member,
    pub file: usize,
    pub refid: String,
    pub group: Option<usize>,
    pub fp: &'a str,
}

pub struct CompoundNode<'a> {
    pub c: &'a Compound,
    pub file: usize,
    pub refid: String,
    pub members: Vec<usize>,
    pub inner: Vec<usize>,
    pub fp: &'a str,
}

#[derive(Default)]
pub struct GroupNode {
    pub name: String,
    pub title: String,
    pub refid: String,
    pub docs: Docs,
    pub parents: Vec<usize>,
    pub children: Vec<usize>,
    pub members: Vec<usize>,
    pub compounds: Vec<usize>,
    pub files: BTreeSet<usize>,
}

pub struct DirNode {
    pub path: String,
    pub refid: String,
    pub dirs: Vec<usize>,
    pub files: Vec<usize>,
}

/// One `@deprecated`, `@todo`, `@bug` or `@test` entry.
pub struct XrefEntry<'a> {
    pub number: usize,
    pub owner: Owner,
    pub body: &'a [Para],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Owner {
    Member(usize),
    Compound(usize),
    File(usize),
    Group(usize),
    Value(usize, usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub refid: String,
    /// `kindref="member"` or `"compound"`.
    pub member: bool,
    /// Replacement link text, such as a group title.
    pub title: Option<String>,
}

#[derive(Debug, Clone, Copy)]
enum Sym {
    Member(usize),
    Value(usize, usize),
    Compound(usize),
}

/// Where a name is used, which decides between equal names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Ctx {
    pub file: Option<usize>,
    /// Struct or union whose members are in scope.
    pub scope: Option<String>,
    /// The entity being documented, never linked to from its own declaration.
    pub this: Option<String>,
    /// `typedef struct T T;` is the exception: `T` links to the typedef when no
    /// `struct T` is defined.
    pub typedef: bool,
}

pub struct World<'a> {
    pub files: Vec<FileNode<'a>>,
    pub members: Vec<MemberNode<'a>>,
    pub compounds: Vec<CompoundNode<'a>>,
    pub groups: Vec<GroupNode>,
    pub dirs: Vec<DirNode>,
    pub file_members: Vec<Vec<usize>>,
    /// First xref number of each file, by key.
    pub xref_base: Vec<HashMap<String, usize>>,
    names: HashMap<&'a str, Vec<Sym>>,
    scoped: HashMap<String, Sym>,
    group_index: HashMap<String, usize>,
    file_names: HashMap<String, Vec<usize>>,
    reach: Vec<HashSet<usize>>,
    pub warnings: Vec<String>,
    /// Files with an `@file` block.
    documented: Vec<bool>,
    extract_all: bool,
    extract_static: bool,
}

/// Counter for Markdown headings, kept beside those of the collected pages.
pub const HEADINGS: &str = "autotoc";

pub const XREF_KEYS: [&str; 4] = ["todo", "test", "bug", "deprecated"];

fn basename(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

/// Shortest names that tell files with equal base names apart: everything
/// after the directory they share.
fn disk_names(shown: &[&str]) -> Vec<String> {
    let mut by_base: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, p) in shown.iter().enumerate() {
        let b = basename(p);
        by_base.entry(fold(b)).or_default().push(i);
    }
    let mut out = vec![String::new(); shown.len()];
    for ix in by_base.values() {
        if let [only] = ix[..] {
            out[only] = basename(shown[only]).to_string();
            continue;
        }
        let split: Vec<Vec<&str>> = ix.iter().map(|&i| shown[i].split('/').collect()).collect();
        let mut n = 0;
        while split.iter().all(|s| s.len() > n + 1 && s[n] == split[0][n]) {
            n += 1;
        }
        for (k, &i) in ix.iter().enumerate() {
            out[i] = split[k][n..].join("/");
        }
    }
    out
}

/// The id Doxygen derives from a member's declaration.
pub fn anchor(m: &Member, redefined: usize) -> String {
    let mut s = format!("{}{}{}", m.definition, m.name, m.args);
    if redefined > 0 {
        s.push_str(&format!(":{redefined}"));
    }
    format!("a{}", md5::hex(s.as_bytes()))
}

fn value_anchor(scope: Option<&str>, v: &EnumValue) -> String {
    let q = scope.map_or_else(|| v.name.clone(), |s| format!("{s}::{}", v.name));
    format!("a{}", md5::hex(format!("@ {q}{}", v.name).as_bytes()))
}

pub struct FileInput<'a> {
    pub abs: String,
    pub facts: &'a FileFacts,
    pub member_fps: &'a [String],
    pub compound_fps: &'a [String],
}

impl<'a> World<'a> {
    #[allow(clippy::too_many_lines)]
    pub fn build(cfg: &Config, inputs: &'a [FileInput<'a>]) -> World<'a> {
        let shown: Vec<&str> = inputs.iter().map(|i| i.facts.shown.as_str()).collect();
        let disk = disk_names(&shown);
        let by_abs: HashMap<String, usize> = inputs
            .iter()
            .enumerate()
            .map(|(i, f)| (fold(&f.abs), i))
            .collect();
        let mut files: Vec<FileNode> = inputs
            .iter()
            .enumerate()
            .map(|(i, f)| FileNode {
                facts: f.facts,
                refid: escape_name(&disk[i]),
                base: basename(shown[i]).to_string(),
                includes: f
                    .facts
                    .includes
                    .iter()
                    .map(|inc| {
                        let t = inc.resolved.as_ref().and_then(|r| by_abs.get(&fold(r)));
                        (inc.spec.clone(), inc.local, t.copied())
                    })
                    .collect(),
                included_by: Vec::new(),
            })
            .collect();
        // An include that no search path resolves still names an input file if
        // only one input path ends in it.
        let mut by_tail: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, s) in shown.iter().enumerate() {
            let s = fold(s);
            by_tail.entry(s.clone()).or_default().push(i);
            for (k, _) in s.match_indices('/') {
                by_tail.entry(s[k + 1..].to_string()).or_default().push(i);
            }
        }
        for f in &mut files {
            for inc in f.includes.iter_mut().filter(|x| x.2.is_none()) {
                if let Some([only]) = by_tail.get(&fold(&inc.0)).map(Vec::as_slice) {
                    inc.2 = Some(*only);
                }
            }
        }
        for i in 0..files.len() {
            let mut seen = HashSet::new();
            for (_, local, t) in files[i].includes.clone() {
                if let Some(t) = t.filter(|t| seen.insert(*t)) {
                    files[t].included_by.push((i, local));
                }
            }
        }
        let reach = (0..files.len())
            .map(|i| {
                let mut seen = HashSet::from([i]);
                let mut todo = vec![i];
                while let Some(k) = todo.pop() {
                    for t in files[k].includes.iter().filter_map(|x| x.2) {
                        if seen.insert(t) {
                            todo.push(t);
                        }
                    }
                }
                seen
            })
            .collect();

        let mut w = World {
            files,
            members: Vec::new(),
            compounds: Vec::new(),
            groups: Vec::new(),
            dirs: Vec::new(),
            file_members: Vec::new(),
            xref_base: Vec::new(),
            names: HashMap::new(),
            scoped: HashMap::new(),
            group_index: HashMap::new(),
            file_names: by_tail,
            reach,
            warnings: Vec::new(),
            documented: Vec::new(),
            extract_all: cfg.extract_all,
            extract_static: cfg.extract_static,
        };
        w.number_xrefs(inputs);
        w.add_groups(inputs);
        w.add_symbols(inputs);
        w.documented = (0..w.files.len())
            .map(|i| w.file_docs(i).iter().any(|(_, d)| !d.is_empty()))
            .collect();
        // Paths are shown relative to these directories.
        let mut roots = vec![format!("{}/", cfg.base.to_string_lossy())];
        roots.extend(cfg.strip_from_path.iter().map(|p| format!("{p}/")));
        for r in &mut roots {
            *r = fold(&r.replace('\\', "/"));
        }
        w.add_dirs(&roots);
        w
    }

    fn add_groups(&mut self, inputs: &[FileInput]) {
        let mut titled: HashSet<usize> = HashSet::new();
        let mut started: HashSet<usize> = HashSet::new();
        // Groups with a @defgroup are listed before those with only @addtogroup.
        for defined in [true, false] {
            for g in inputs.iter().flat_map(|f| &f.facts.groups) {
                if g.defines == defined && !self.group_index.contains_key(&g.name) {
                    let mut title = g.name.clone();
                    if let Some(c) = title.get(..1) {
                        title = c.to_uppercase() + &title[1..];
                    }
                    self.group_index.insert(g.name.clone(), self.groups.len());
                    self.groups.push(GroupNode {
                        name: g.name.clone(),
                        title,
                        refid: format!("group__{}", escape_name(&g.name)),
                        ..GroupNode::default()
                    });
                }
            }
        }
        for (fi, f) in inputs.iter().enumerate() {
            for g in &f.facts.groups {
                let i = self.group_index[&g.name];
                self.groups[i].files.insert(fi);
                if let Some(t) = &g.title {
                    if titled.insert(i) {
                        self.groups[i].title.clone_from(t);
                    } else if self.groups[i].title != *t {
                        self.warnings.push(format!(
                            "{}: group {}: title \"{t}\" ignored, \"{}\" came first",
                            f.facts.shown, g.name, self.groups[i].title
                        ));
                    }
                }
                let mut docs = Docs {
                    ingroups: Vec::new(),
                    ..g.docs.clone()
                };
                renumber(&mut docs.brief, &self.xref_base[fi]);
                renumber(&mut docs.detail, &self.xref_base[fi]);
                // Later blocks only add to the details.
                if !started.insert(i) {
                    let mut all = std::mem::take(&mut docs.brief);
                    all.append(&mut docs.detail);
                    docs.detail = all;
                }
                let into = &mut self.groups[i].docs;
                into.brief.append(&mut docs.brief);
                into.detail.append(&mut docs.detail);
            }
        }
        for f in inputs {
            for g in &f.facts.groups {
                let child = self.group_index[&g.name];
                let mut parents: Vec<&String> = g.docs.ingroups.iter().collect();
                if parents.is_empty() {
                    parents.extend(&g.parent);
                }
                for p in parents {
                    match self.group_index.get(p) {
                        Some(&p) if p != child => {
                            if !self.groups[p].children.contains(&child) {
                                self.groups[p].children.push(child);
                                self.groups[child].parents.push(p);
                            }
                        }
                        Some(_) => {}
                        None => self.warnings.push(format!(
                            "{}: group `{p}` does not exist, `@ingroup` ignored",
                            f.facts.shown
                        )),
                    }
                }
            }
        }
    }

    fn number_xrefs(&mut self, inputs: &[FileInput]) {
        let mut next: HashMap<String, usize> = HashMap::new();
        for f in inputs {
            self.xref_base.push(next.clone());
            for (k, n) in &f.facts.xref_counts {
                *next.entry(k.clone()).or_default() += n;
            }
        }
    }

    /// Undocumented symbols are printed but, without EXTRACT_ALL, not linked to.
    /// File-level symbols also need a documented file or group around them.
    fn linkable(&self, s: Sym) -> bool {
        if self.extract_all {
            return true;
        }
        match s {
            Sym::Member(i) | Sym::Value(i, _) => {
                let n = &self.members[i];
                let own = match s {
                    Sym::Value(_, k) => &n.m.values[k].docs,
                    _ => &n.m.docs,
                };
                !own.is_empty()
                    && (n.group.is_some() || n.m.scope.is_some() || self.documented[n.file])
            }
            Sym::Compound(_) => true,
        }
    }

    /// Whether a struct's page names the header that defines it.
    pub fn shows_header(&self, compound: usize) -> bool {
        let c = self.compounds[compound].c;
        !c.name.contains('@') && (self.extract_all || !c.docs.is_empty())
    }

    fn add_symbols(&mut self, inputs: &'a [FileInput<'a>]) {
        for (fi, f) in inputs.iter().enumerate() {
            let mut ids: HashMap<String, usize> = HashMap::new();
            let base = self.compounds.len();
            for (ci, c) in f.facts.compounds.iter().enumerate() {
                let groups = self.groups_of(&c.docs, c.group.as_ref(), &f.facts.shown, true);
                let i = self.compounds.len();
                for g in &groups {
                    self.groups[*g].compounds.push(i);
                }
                self.compounds.push(CompoundNode {
                    c,
                    file: fi,
                    refid: format!("{}{}", c.kind.xml(), escape_name(&c.shown)),
                    members: Vec::new(),
                    inner: Vec::new(),
                    fp: &f.compound_fps[ci],
                });
                if let Some(p) = c.parent {
                    self.compounds[base + p].inner.push(i);
                }
                self.names
                    .entry(&c.name)
                    .or_default()
                    .push(Sym::Compound(i));
            }
            let mut own = Vec::new();
            for (mi, m) in f.facts.members.iter().enumerate() {
                let i = self.members.len();
                let scope = m.scope.map(|s| base + s);
                let group = if scope.is_none() || m.kind == MemberKind::Enum {
                    let found =
                        self.groups_of(&m.docs, m.group.as_ref(), &f.facts.shown, scope.is_none());
                    found.first().copied()
                } else {
                    None
                };
                let host = match (group, scope) {
                    (Some(g), _) => format!("{}_1g", self.groups[g].refid),
                    (None, Some(s)) => format!("{}_1", self.compounds[s].refid),
                    (None, None) => format!("{}_1", self.files[fi].refid),
                };
                let mut id = format!("{host}{}", anchor(m, 0));
                let n = ids.entry(id.clone()).or_default();
                if *n > 0 {
                    id = format!("{host}{}", anchor(m, *n));
                }
                *n += 1;
                if let Some(g) = group {
                    self.groups[g].members.push(i);
                }
                match scope {
                    Some(s) => {
                        self.compounds[s].members.push(i);
                        let q = format!("{}::{}", self.compounds[s].c.name, m.name);
                        self.scoped.entry(q).or_insert(Sym::Member(i));
                        if m.kind == MemberKind::Enum {
                            for (k, v) in m.values.iter().enumerate() {
                                self.names
                                    .entry(&v.name)
                                    .or_default()
                                    .push(Sym::Value(i, k));
                            }
                        }
                    }
                    None => {
                        own.push(i);
                        self.names.entry(&m.name).or_default().push(Sym::Member(i));
                        for (k, v) in m.values.iter().enumerate() {
                            self.names
                                .entry(&v.name)
                                .or_default()
                                .push(Sym::Value(i, k));
                        }
                    }
                }
                self.members.push(MemberNode {
                    m,
                    file: fi,
                    refid: id,
                    group,
                    fp: &f.member_fps[mi],
                });
            }
            self.file_members.push(own);
        }
    }

    fn groups_of(
        &mut self,
        d: &Docs,
        around: Option<&String>,
        shown: &str,
        warn: bool,
    ) -> Vec<usize> {
        let mut out = Vec::new();
        for g in &d.ingroups {
            match self.group_index.get(g) {
                Some(&i) if !out.contains(&i) => out.push(i),
                Some(_) => {}
                None if warn => self.warnings.push(format!(
                    "{shown}: group `{g}` does not exist, `@ingroup` ignored"
                )),
                None => {}
            }
        }
        if out.is_empty() {
            out.extend(around.and_then(|g| self.group_index.get(g)).copied());
        }
        out
    }

    fn add_dirs(&mut self, roots: &[String]) {
        let mut paths: BTreeSet<String> = BTreeSet::new();
        for f in &self.files {
            if let Some((d, _)) = f.facts.shown.rsplit_once('/') {
                paths.insert(d.to_string());
            }
        }
        // Directories above them, down from the one that shown paths start at.
        for p in paths.clone() {
            let mut d = p.as_str();
            while let Some((up, _)) = d.rsplit_once('/') {
                if up.is_empty()
                    || roots
                        .iter()
                        .any(|r| r.starts_with(&fold(&format!("{up}/"))))
                {
                    break;
                }
                paths.insert(up.to_string());
                d = up;
            }
        }
        // Doxygen orders them by their own name, not by path.
        let mut list: Vec<String> = paths.into_iter().collect();
        list.sort_by_key(|p| p.rsplit('/').next().unwrap_or(p).to_lowercase());
        for p in &list {
            self.dirs.push(DirNode {
                path: p.clone(),
                refid: format!("dir_{}", md5::hex(format!("{p}/").as_bytes())),
                dirs: Vec::new(),
                files: Vec::new(),
            });
        }
        for (i, p) in list.iter().enumerate() {
            if let Some((up, _)) = p.rsplit_once('/')
                && let Some(k) = list.iter().position(|x| x == up)
            {
                self.dirs[k].dirs.push(i);
            }
        }
        for (fi, f) in self.files.iter().enumerate() {
            if let Some((d, _)) = f.facts.shown.rsplit_once('/')
                && let Some(k) = list.iter().position(|x| x == d)
            {
                self.dirs[k].files.push(fi);
            }
        }
    }

    pub fn value_refid(&self, member: usize, value: usize) -> String {
        let n = &self.members[member];
        let scope =
            n.m.scope
                .map(|s| self.files[n.file].facts.compounds[s].name.as_str());
        let a = value_anchor(scope, &n.m.values[value]);
        match n.group {
            Some(_) => {
                let (host, own) = n.refid.split_at(n.refid.len() - 34);
                format!("{host}g{own}{a}")
            }
            None => format!("{}{a}", n.refid),
        }
    }

    /// Header name shown in a struct's `#include` line.
    pub fn include_name(&self, file: usize) -> String {
        self.files[file].base.clone()
    }

    /// `@file` blocks that document a file, with the file that contains each.
    pub fn file_docs(&self, file: usize) -> Vec<(usize, &Docs)> {
        let mut out = Vec::new();
        for (i, f) in self.files.iter().enumerate() {
            for d in &f.facts.file_docs {
                let here = if d.name.is_empty() {
                    i == file
                } else {
                    // Prefer the file itself when its own name is given.
                    let own = |k: usize| {
                        let s = fold(&self.files[k].facts.shown);
                        let n = fold(&d.name);
                        s == n || s.ends_with(&format!("/{n}"))
                    };
                    if own(i) { i == file } else { own(file) }
                };
                if here {
                    out.push((i, &d.docs));
                }
            }
        }
        out
    }

    /// Files in the order Doxygen lists them: grouped by base name.
    pub fn file_order(&self) -> Vec<usize> {
        let mut order: Vec<usize> = Vec::new();
        let mut done = HashSet::new();
        for i in 0..self.files.len() {
            if !done.insert(self.files[i].base.to_lowercase()) {
                continue;
            }
            let b = self.files[i].base.to_lowercase();
            order.extend((i..self.files.len()).filter(|&k| self.files[k].base.to_lowercase() == b));
        }
        order
    }

    pub fn compound_order(&self) -> Vec<usize> {
        let mut v: Vec<usize> = (0..self.compounds.len()).collect();
        v.sort_by_key(|&i| {
            let n = &self.compounds[i].c.shown;
            (n.rsplit("::").next().unwrap_or(n).to_lowercase(), n, i)
        });
        v
    }

    fn sym_file(&self, s: Sym) -> usize {
        match s {
            Sym::Member(i) | Sym::Value(i, _) => self.members[i].file,
            Sym::Compound(i) => self.compounds[i].file,
        }
    }

    fn target(&self, s: Sym) -> Target {
        let (refid, member) = match s {
            Sym::Member(i) => (self.members[i].refid.clone(), true),
            Sym::Value(i, k) => (self.value_refid(i, k), true),
            Sym::Compound(i) => (self.compounds[i].refid.clone(), false),
        };
        Target {
            refid,
            member,
            title: None,
        }
    }

    fn group_target(&self, name: &str, tr: &Trace) -> Option<Target> {
        tr.read('g', name);
        let g = &self.groups[*self.group_index.get(name)?];
        Some(Target {
            refid: g.refid.clone(),
            member: false,
            title: Some(g.title.clone()),
        })
    }

    fn file_target(&self, name: &str, tr: &Trace) -> Option<Target> {
        let key = fold(name);
        tr.read('f', &key);
        match self.file_names.get(&key).map(Vec::as_slice) {
            Some([f]) => Some(Target {
                refid: self.files[*f].refid.clone(),
                member: false,
                title: None,
            }),
            _ => None,
        }
    }

    /// Find a symbol. Among equal names, prefer the same file, then a file it
    /// includes, then the first one another file could see.
    fn find(&self, ctx: &Ctx, name: &str, tr: &Trace, want: &dyn Fn(Sym) -> bool) -> Option<Sym> {
        let mut scope = ctx.scope.as_deref();
        while let Some(q) = scope {
            let full = format!("{q}::{name}");
            tr.read('q', &full);
            if let Some(&x) = self
                .scoped
                .get(&full)
                .filter(|&&x| want(x) && self.linkable(x))
            {
                return Some(x);
            }
            scope = q.rsplit_once("::").map(|x| x.0);
        }
        if name.contains("::") {
            tr.read('q', name);
            if let Some(&x) = self
                .scoped
                .get(name)
                .filter(|&&x| want(x) && self.linkable(x))
            {
                return Some(x);
            }
        }
        tr.read('n', name);
        // A static symbol is only known inside its own file.
        let mut c = self.names.get(name)?.iter().copied().filter(|&s| {
            let private = matches!(s, Sym::Member(i) if self.members[i].m.is_static);
            want(s)
                && self.linkable(s)
                && (!private || self.extract_static && ctx.file == Some(self.sym_file(s)))
        });
        let first = c.next()?;
        let Some(second) = c.next() else {
            return Some(first);
        };
        if let Some(f) = ctx.file {
            tr.read('r', &self.files[f].facts.shown);
        }
        [first, second].into_iter().chain(c).min_by_key(|&s| {
            let f = self.sym_file(s);
            match ctx.file {
                Some(c) if c == f => 0,
                Some(c) if self.reach[c].contains(&f) => 1,
                _ => 2,
            }
        })
    }

    fn is_type(&self, s: Sym) -> bool {
        match s {
            Sym::Member(i) => {
                matches!(
                    self.members[i].m.kind,
                    MemberKind::Typedef | MemberKind::Enum
                )
            }
            Sym::Compound(_) => true,
            Sym::Value(..) => false,
        }
    }

    /// Resolve a word in documentation, following Doxygen's autolink rules.
    pub fn word(&self, ctx: &Ctx, w: &str, any: bool, tr: &Trace) -> Option<Target> {
        let explicit = w.starts_with('#') || w.starts_with("::");
        let plain = w.trim_start_matches('#').trim_start_matches("::");
        let (name, args) = plain
            .find('(')
            .map_or((plain, None), |p| (&plain[..p], Some(&plain[p..])));
        let q = name.replace(['.', '#'], "::");
        let scoped = explicit || q.contains("::");
        if let Some(a) = args {
            let want = |s: Sym| {
                let Sym::Member(i) = s else {
                    return false;
                };
                let m = self.members[i].m;
                match m.kind {
                    MemberKind::Define => true,
                    MemberKind::Function => a == "()" || same_args(m, a),
                    MemberKind::Enum => false,
                    _ => a == "()" || (!m.args.is_empty() && same_text(&m.args, a)),
                }
            };
            return self.find(ctx, &q, tr, &want).map(|s| self.target(s));
        }
        if !any && !scoped && name.chars().all(|c| c.is_ascii_lowercase()) {
            return None;
        }
        let found = self
            .find(ctx, &q, tr, &|s| matches!(s, Sym::Compound(_)))
            .or_else(|| self.find(ctx, &q, tr, &|s| any || scoped || self.is_type(s)));
        if let Some(s) = found {
            return Some(self.target(s));
        }
        if any && let Some(t) = self.group_target(name, tr) {
            return Some(t);
        }
        if name.contains('.') {
            return self.file_target(name, tr);
        }
        None
    }

    /// Resolve the target of `@ref`.
    pub fn reference(&self, ctx: &Ctx, t: &str, tr: &Trace) -> Option<Target> {
        self.group_target(t, tr)
            .or_else(|| self.word(ctx, t, true, tr))
            .or_else(|| self.file_target(t, tr))
    }

    /// Resolve an identifier inside a declaration.
    pub fn code(&self, ctx: &Ctx, w: &str, tr: &Trace) -> Option<Target> {
        if w.contains('@') {
            return None; // an unnamed struct
        }
        if ctx.this.as_deref() == Some(w) {
            let own = |s: Sym| matches!(s, Sym::Member(_));
            return match self.find(ctx, w, tr, &|s| matches!(s, Sym::Compound(_))) {
                None if ctx.typedef => self.find(ctx, w, tr, &own).map(|s| self.target(s)),
                _ => None,
            };
        }
        self.find(ctx, w, tr, &|s| matches!(s, Sym::Compound(_)))
            .or_else(|| self.find(ctx, w, tr, &|_| true))
            .map(|s| self.target(s))
    }

    /// Current value of a key that `Trace` recorded. Output that read a key
    /// stays valid while the key's value stays the same.
    pub fn probe(&self, key: &str) -> String {
        let (tag, name) = key.split_at(1);
        let sym = |s: Sym| {
            let t = self.target(s);
            let m = match s {
                Sym::Member(i) => {
                    let m = self.members[i].m;
                    let k = (m.kind, m.is_static, self.linkable(s));
                    format!("{k:?} {} {}", m.args, types_of(m))
                }
                Sym::Value(..) => format!("value {}", self.linkable(s)),
                Sym::Compound(_) => format!("compound {}", self.linkable(s)),
            };
            format!(
                "{} {m} {}\n",
                t.refid,
                self.files[self.sym_file(s)].facts.shown
            )
        };
        match tag {
            "n" => self
                .names
                .get(name)
                .map_or(String::new(), |v| v.iter().map(|&s| sym(s)).collect()),
            "q" => self.scoped.get(name).map_or(String::new(), |&s| sym(s)),
            "g" => self.group_index.get(name).map_or(String::new(), |&g| {
                format!("{} {}", self.groups[g].refid, self.groups[g].title)
            }),
            "f" => self.file_names.get(name).map_or(String::new(), |v| {
                v.iter()
                    .map(|&f| format!("{}\n", self.files[f].refid))
                    .collect()
            }),
            _ => self
                .files
                .iter()
                .position(|f| f.facts.shown == name)
                .map_or(String::new(), |i| {
                    let mut v: Vec<&str> = self.reach[i]
                        .iter()
                        .map(|&k| self.files[k].facts.shown.as_str())
                        .collect();
                    v.sort_unstable();
                    v.join("\n")
                }),
        }
    }

    /// Entries of one collected page, such as every `@deprecated`.
    pub fn xrefs(&self, key: &str) -> Vec<XrefEntry<'_>> {
        let base = |f: usize| self.xref_base[f].get(key).copied().unwrap_or(0);
        let mut out = Vec::new();
        for (i, m) in self.members.iter().enumerate() {
            scan_xrefs(&m.m.docs, key, base(m.file), Owner::Member(i), &mut out);
            for (k, v) in m.m.values.iter().enumerate() {
                scan_xrefs(&v.docs, key, base(m.file), Owner::Value(i, k), &mut out);
            }
        }
        for (i, c) in self.compounds.iter().enumerate() {
            scan_xrefs(&c.c.docs, key, base(c.file), Owner::Compound(i), &mut out);
        }
        for (i, f) in self.files.iter().enumerate() {
            for d in &f.facts.file_docs {
                scan_xrefs(&d.docs, key, base(i), Owner::File(i), &mut out);
            }
        }
        for (i, g) in self.groups.iter().enumerate() {
            // Group text is merged from several files, so it is numbered already.
            scan_xrefs(&g.docs, key, 0, Owner::Group(i), &mut out);
        }
        out
    }
}

fn scan_xrefs<'d>(d: &'d Docs, key: &str, base: usize, owner: Owner, out: &mut Vec<XrefEntry<'d>>) {
    fn walk<'d>(p: &'d [Para], key: &str, f: &mut dyn FnMut(usize, &'d [Para])) {
        for n in p.iter().flatten() {
            match n {
                Node::Xref { key: k, seq, body } => {
                    if k == key {
                        f(*seq, body);
                    }
                    walk(body, key, f);
                }
                Node::Section { body, .. } | Node::Quote(body) => walk(body, key, f),
                Node::Sect { title, body, .. } => {
                    walk(std::slice::from_ref(title), key, f);
                    walk(body, key, f);
                }
                Node::List { items, .. } => items.iter().for_each(|i| walk(i, key, f)),
                Node::Params { items, .. } => items.iter().for_each(|i| walk(&i.body, key, f)),
                _ => {}
            }
        }
    }
    for p in [&d.brief, &d.detail] {
        walk(p, key, &mut |seq, body| {
            out.push(XrefEntry {
                number: base + seq,
                owner,
                body,
            });
        });
    }
}

/// Add each file's base to the entry numbers in group documentation.
fn renumber(paras: &mut [Para], base: &HashMap<String, usize>) {
    for n in paras.iter_mut().flatten() {
        match n {
            Node::Xref { key, seq, body } => {
                *seq += base.get(key).copied().unwrap_or(0);
                renumber(body, base);
            }
            Node::Sect { seq, body, .. } => {
                *seq += base.get(HEADINGS).copied().unwrap_or(0);
                renumber(body, base);
            }
            Node::Section { body, .. } | Node::Quote(body) => renumber(body, base),
            Node::List { items, .. } => items.iter_mut().for_each(|i| renumber(i, base)),
            Node::Params { items, .. } => {
                items.iter_mut().for_each(|i| renumber(&mut i.body, base));
            }
            _ => {}
        }
    }
}

fn same_text(a: &str, b: &str) -> bool {
    let sq = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    sq(a) == sq(b)
}

fn types_of(m: &Member) -> String {
    let t: Vec<String> = m
        .params
        .iter()
        .map(|p| format!("{}{}", p.ty, p.array.as_deref().unwrap_or("")))
        .collect();
    format!("({})", t.join(","))
}

/// Whether `(…)` in a comment names this function's parameters, with or without
/// their names.
fn same_args(m: &Member, a: &str) -> bool {
    same_text(&m.args, a) || same_text(&types_of(m), a)
}

/// The global facts one output read, as keys for `World::probe`.
#[derive(Default)]
pub struct Trace(RefCell<BTreeSet<String>>);

impl Trace {
    fn read(&self, tag: char, name: &str) {
        self.0.borrow_mut().insert(format!("{tag}{name}"));
    }

    pub fn keys(self) -> Vec<String> {
        self.0.into_inner().into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_like_doxygen() {
        assert_eq!(escape_name("sys/commit.h"), "sys_2commit_8h");
        assert_eq!(escape_name("git_blame"), "git__blame");
        assert_eq!(
            escape_name("outer::[struct].inner"),
            "outer_1_1_0fstruct_0e_8inner"
        );
    }

    #[test]
    fn ambiguous_file_names_use_the_differing_part() {
        assert_eq!(
            disk_names(&["i/g/commit.h", "i/g/sys/commit.h", "i/g/x.h"]),
            ["commit.h", "sys/commit.h", "x.h"]
        );
        assert_eq!(
            disk_names(&["inc/sub/x.h", "other/x.h"]),
            ["inc/sub/x.h", "other/x.h"]
        );
    }
}
