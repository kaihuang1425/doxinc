//! Doxygen 1.18 compatible XML.

use crate::model::*;
use crate::world::{Ctx, HEADINGS, Owner, Target, Trace, World, XREF_KEYS};
use std::fmt::Write;

/// Schema version written to the XML, which readers such as Breathe check.
pub const DOXYGEN_VERSION: &str = "1.18.0";

/// One XML file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Unit {
    Compound(usize),
    File(usize),
    Group(usize),
    Page(usize),
    Dir(usize),
    Index,
}

pub struct Rendered {
    pub xml: String,
    pub reads: Vec<String>,
    pub warnings: Vec<String>,
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&apos;"),
            '\n' | '\t' => o.push(c),
            c if (c as u32) < 32 => {} // not allowed in XML 1.0
            c => o.push(c),
        }
    }
    o
}

fn yes(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

pub fn page_title(key: &str) -> &'static str {
    match key {
        "deprecated" => "Deprecated List",
        "todo" => "Todo List",
        "bug" => "Bug List",
        _ => "Test List",
    }
}

fn xref_title(key: &str) -> &'static str {
    match key {
        "deprecated" => "Deprecated",
        "todo" => "Todo",
        "bug" => "Bug",
        _ => "Test",
    }
}

/// Every XML file of this world, in index order.
pub fn units(w: &World) -> Vec<Unit> {
    let mut v: Vec<Unit> = Vec::new();
    v.extend(w.compound_order().into_iter().map(Unit::Compound));
    v.extend(w.file_order().into_iter().map(Unit::File));
    v.extend((0..w.groups.len()).map(Unit::Group));
    v.extend(
        (0..XREF_KEYS.len())
            .filter(|&k| !w.xrefs(XREF_KEYS[k]).is_empty())
            .map(Unit::Page),
    );
    v.extend((0..w.dirs.len()).map(Unit::Dir));
    v.push(Unit::Index);
    v
}

pub fn refid(w: &World, u: Unit) -> String {
    match u {
        Unit::Compound(i) => w.compounds[i].refid.clone(),
        Unit::File(i) => w.files[i].refid.clone(),
        Unit::Group(i) => w.groups[i].refid.clone(),
        Unit::Page(k) => XREF_KEYS[k].to_string(),
        Unit::Dir(i) => w.dirs[i].refid.clone(),
        Unit::Index => "index".to_string(),
    }
}

/// Where an output comes from, for messages.
pub fn source(w: &World, u: Unit) -> (String, usize) {
    match u {
        Unit::Compound(i) => {
            let c = &w.compounds[i];
            (w.files[c.file].facts.shown.clone(), c.c.loc.line)
        }
        Unit::File(i) => (w.files[i].facts.shown.clone(), 1),
        _ => (refid(w, u), 0),
    }
}

struct Section {
    kind: &'static str,
    header: Option<usize>,
    members: Vec<usize>,
}

/// The order in which Doxygen lists kinds of member on file pages.
const FILE_KINDS: [MemberKind; 5] = [
    MemberKind::Define,
    MemberKind::Enum,
    MemberKind::Typedef,
    MemberKind::Variable,
    MemberKind::Function,
];

/// On group pages, macros come last.
const GROUP_KINDS: [MemberKind; 5] = [
    MemberKind::Enum,
    MemberKind::Typedef,
    MemberKind::Variable,
    MemberKind::Function,
    MemberKind::Define,
];

fn section_kind(k: MemberKind) -> &'static str {
    match k {
        MemberKind::Define => "define",
        MemberKind::Enum => "enum",
        MemberKind::Typedef => "typedef",
        MemberKind::Variable => "var",
        MemberKind::Function => "func",
    }
}

/// Members in the sections Doxygen prints: `@name` groups, then one per kind.
fn sections(w: &World, members: &[usize], kinds: [MemberKind; 5]) -> Vec<Section> {
    let mut out: Vec<Section> = Vec::new();
    let mut named: Vec<(usize, usize)> = Vec::new();
    // Members of `@name` groups come by kind, and so do the groups.
    let by_kind = kinds
        .iter()
        .flat_map(|&k| members.iter().filter(move |&&i| w.members[i].m.kind == k));
    for &i in by_kind {
        let n = &w.members[i];
        let Some(g) = n.m.member_group else { continue };
        let at = named
            .iter()
            .position(|&k| k == (n.file, g))
            .unwrap_or_else(|| {
                named.push((n.file, g));
                out.push(Section {
                    kind: "user-defined",
                    header: Some(g),
                    members: Vec::new(),
                });
                out.len() - 1
            });
        out[at].members.push(i);
    }
    for k in kinds {
        let v: Vec<usize> = members
            .iter()
            .copied()
            .filter(|&i| w.members[i].m.member_group.is_none() && w.members[i].m.kind == k)
            .collect();
        if !v.is_empty() {
            out.push(Section {
                kind: section_kind(k),
                header: None,
                members: v,
            });
        }
    }
    out
}

fn struct_sections(w: &World, members: &[usize]) -> Vec<Section> {
    let mut out = sections(w, members, FILE_KINDS);
    out.retain(|s| s.kind == "user-defined");
    for (kind, types) in [("public-type", true), ("public-attrib", false)] {
        let v: Vec<usize> = members
            .iter()
            .copied()
            .filter(|&i| {
                let m = w.members[i].m;
                m.member_group.is_none()
                    && matches!(m.kind, MemberKind::Enum | MemberKind::Typedef) == types
            })
            .collect();
        if !v.is_empty() {
            out.push(Section {
                kind,
                header: None,
                members: v,
            });
        }
    }
    out
}

/// Everything a unit prints apart from the names it looks up. The unit has to
/// be rendered again when this value changes.
pub fn plan(w: &World, u: Unit) -> String {
    use crate::fp;
    let member = |i: &usize| {
        let n = &w.members[*i];
        let g =
            n.m.member_group
                .map(|g| &w.files[n.file].facts.member_groups[g]);
        (
            &n.refid,
            n.fp,
            n.group,
            g,
            xref_bases(w, n.file, &n.m.docs, &n.m.values),
        )
    };
    match u {
        Unit::Compound(i) => {
            let c = &w.compounds[i];
            let inner: Vec<_> = c
                .inner
                .iter()
                .map(|&k| (&w.compounds[k].refid, &w.compounds[k].c.shown))
                .collect();
            let f = &w.files[c.file];
            let members: Vec<_> = c.members.iter().map(member).collect();
            fp::of(&(
                c.fp,
                &c.refid,
                &f.refid,
                &f.facts.shown,
                &w.include_name(c.file),
                inner,
                members,
                xref_bases(w, c.file, &c.c.docs, &[]),
                heading_host(w, i),
            ))
        }
        Unit::File(i) => {
            let f = &w.files[i];
            let inc: Vec<_> = f
                .includes
                .iter()
                .map(|(s, l, t)| (s, l, t.map(|t| &w.files[t].refid)))
                .collect();
            let by: Vec<_> = f
                .included_by
                .iter()
                .map(|&(t, l)| (&w.files[t].refid, &w.files[t].facts.shown, l))
                .collect();
            let inner: Vec<_> = compounds_of(w, i)
                .map(|k| (&w.compounds[k].refid, &w.compounds[k].c.shown))
                .collect();
            let members: Vec<_> = w.file_members[i].iter().map(member).collect();
            let docs = w.file_docs(i);
            let bases: Vec<_> = docs
                .iter()
                .map(|(k, d)| xref_bases(w, *k, d, &[]))
                .collect();
            fp::of(&(
                &f.refid,
                &f.facts.shown,
                inc,
                by,
                inner,
                members,
                docs,
                bases,
            ))
        }
        Unit::Group(i) => {
            let g = &w.groups[i];
            let inner: Vec<_> = g
                .compounds
                .iter()
                .map(|&k| (&w.compounds[k].refid, &w.compounds[k].c.shown))
                .collect();
            let kids: Vec<_> = g
                .children
                .iter()
                .map(|&k| (&w.groups[k].refid, &w.groups[k].title))
                .collect();
            let files: Vec<_> = g
                .members
                .iter()
                .map(|&m| &w.files[w.members[m].file].facts.shown)
                .collect();
            let members: Vec<_> = g.members.iter().map(member).collect();
            fp::of(&(
                &g.refid, &g.name, &g.title, &g.docs, inner, kids, files, members,
            ))
        }
        Unit::Page(k) => {
            let v: Vec<_> = w
                .xrefs(XREF_KEYS[k])
                .into_iter()
                .map(|e| (e.number, owner_title(w, e.owner), e.body))
                .collect();
            fp::of(&v)
        }
        Unit::Dir(i) => {
            let d = &w.dirs[i];
            let dirs: Vec<_> = d
                .dirs
                .iter()
                .map(|&k| (&w.dirs[k].refid, &w.dirs[k].path))
                .collect();
            let files: Vec<_> = d
                .files
                .iter()
                .map(|&k| (&w.files[k].refid, &w.files[k].base))
                .collect();
            fp::of(&(&d.refid, &d.path, dirs, files))
        }
        // The index is cheap and depends on everything, so it is always rendered.
        Unit::Index => String::new(),
    }
}

/// `typedef struct x {..} x;` has one comment for two symbols. Headings in it
/// keep the ids they have on the page of the typedef.
fn heading_host<'x>(w: &'x World, i: usize) -> Option<&'x str> {
    let c = &w.compounds[i];
    let heading = |p: &Para| matches!(p[..], [Node::Sect { .. }]);
    if !c.c.docs.detail.iter().any(heading) {
        return None;
    }
    let t = w.members.iter().find(|n| {
        n.file == c.file
            && n.m.kind == MemberKind::Typedef
            && n.m.name == c.c.name
            && n.m.docs.detail == c.c.docs.detail
    })?;
    Some(match t.group {
        Some(g) => &w.groups[g].refid,
        None => &w.files[t.file].refid,
    })
}

/// Global numbers of the collected entries inside some documentation.
fn xref_bases(
    w: &World,
    file: usize,
    d: &Docs,
    values: &[EnumValue],
) -> Vec<(&'static str, usize)> {
    fn has(p: &[Para]) -> bool {
        p.iter().flatten().any(|n| match n {
            Node::Xref { .. } => true,
            Node::Sect { .. } => true,
            Node::Section { body, .. } | Node::Quote(body) => has(body),
            Node::List { items, .. } => items.iter().any(|i| has(i)),
            Node::Params { items, .. } => items.iter().any(|i| has(&i.body)),
            _ => false,
        })
    }
    if !(has(&d.brief)
        || has(&d.detail)
        || values
            .iter()
            .any(|v| has(&v.docs.brief) || has(&v.docs.detail)))
    {
        return Vec::new();
    }
    XREF_KEYS
        .iter()
        .chain(&[HEADINGS])
        .map(|k| (*k, w.xref_base[file].get(*k).copied().unwrap_or(0)))
        .collect()
}

/// Structs listed on a file's page. Unnamed nested ones are only on the page of
/// the struct around them.
fn compounds_of<'x>(w: &'x World, file: usize) -> impl Iterator<Item = usize> + 'x {
    (0..w.compounds.len()).filter(move |&k| {
        let c = &w.compounds[k];
        c.file == file && (c.c.parent.is_none() || !c.c.name.contains('@'))
    })
}

struct R<'w, 'a> {
    w: &'w World<'a>,
    tr: Trace,
    o: String,
    warnings: Vec<String>,
    file: usize,
    /// Identifier of the page being written, for the ids of headings.
    host: String,
}

pub fn render(w: &World, u: Unit) -> Rendered {
    let mut r = R {
        w,
        tr: Trace::default(),
        o: String::with_capacity(16 * 1024),
        warnings: Vec::new(),
        file: 0,
        host: refid(w, u),
    };
    r.o.push_str("<?xml version='1.0' encoding='UTF-8' standalone='no'?>\n");
    if u == Unit::Index {
        r.index();
    } else {
        let _ = writeln!(
            r.o,
            "<doxygen xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:noNamespaceSchemaLocation=\"compound.xsd\" version=\"{DOXYGEN_VERSION}\" xml:lang=\"en-US\">"
        );
        match u {
            Unit::Compound(i) => r.compound(i),
            Unit::File(i) => r.file(i),
            Unit::Group(i) => r.group(i),
            Unit::Page(k) => r.page(XREF_KEYS[k]),
            Unit::Dir(i) => r.dir(i),
            Unit::Index => {}
        }
        r.o.push_str("</doxygen>\n");
    }
    Rendered {
        xml: r.o,
        reads: r.tr.keys(),
        warnings: r.warnings,
    }
}

fn owner_title(w: &World, o: Owner) -> (String, &'static str, String, String, String) {
    match o {
        Owner::Member(i) => {
            let n = &w.members[i];
            let name = n.m.scope.map_or_else(
                || n.m.name.clone(),
                |s| format!("{}::{}", w.files[n.file].facts.compounds[s].name, n.m.name),
            );
            (
                n.refid.clone(),
                "Global",
                name,
                n.m.args.clone(),
                n.m.name.clone(),
            )
        }
        Owner::Value(i, k) => {
            let v = &w.members[i].m.values[k];
            (
                w.value_refid(i, k),
                "Global",
                v.name.clone(),
                String::new(),
                v.name.clone(),
            )
        }
        Owner::Compound(i) => {
            let c = &w.compounds[i];
            {
                let word = if c.c.kind.xml() == "union" {
                    "Union"
                } else {
                    "Struct"
                };
                (
                    c.refid.clone(),
                    word,
                    c.c.shown.clone(),
                    String::new(),
                    String::new(),
                )
            }
        }
        Owner::File(i) => (
            w.files[i].refid.clone(),
            "File",
            w.files[i].base.clone(),
            String::new(),
            String::new(),
        ),
        Owner::Group(i) => (
            w.groups[i].refid.clone(),
            "Module",
            w.groups[i].title.clone(),
            String::new(),
            String::new(),
        ),
    }
}

impl R<'_, '_> {
    fn ctx(&self, scope: Option<String>, this: Option<String>) -> Ctx {
        Ctx {
            file: Some(self.file),
            scope,
            this,
            typedef: false,
        }
    }

    fn line(&mut self, indent: usize, s: &str) {
        for _ in 0..indent {
            self.o.push(' ');
        }
        self.o.push_str(s);
        self.o.push('\n');
    }

    fn link(&mut self, t: &Target, text: &str) {
        let kind = if t.member { "member" } else { "compound" };
        let _ = write!(
            self.o,
            "<ref refid=\"{}\" kindref=\"{kind}\">{text}</ref>",
            t.refid
        );
    }

    /// Code with its identifiers linked; strings and comments are left alone.
    fn code(&mut self, ctx: &Ctx, s: &str, sp: bool) {
        let mut plain = String::new();
        let b: Vec<char> = s.chars().collect();
        let mut i = 0;
        let put = |o: &mut String, t: &str| {
            let e = esc(t);
            o.push_str(&if sp { e.replace(' ', "<sp/>") } else { e });
        };
        while i < b.len() {
            let c = b[i];
            let st = i;
            if c.is_alphabetic() || c == '_' {
                // `outer::inner` is one name; `outer::@1` has no page to link to.
                while i < b.len()
                    && (b[i].is_alphanumeric()
                        || b[i] == '_'
                        || b[i] == ':' && b.get(i + 1) == Some(&':')
                        || b[i] == ':' && b[i - 1] == ':'
                        || b[i] == '@' && b[i - 1] == ':')
                {
                    i += 1;
                }
                let w: String = b[st..i].iter().collect();
                // Listings colour these words instead of linking them.
                let word = sp && matches!(&w[..], "bool" | "size_t" | "wchar_t");
                if !word && let Some(t) = self.w.code(ctx, &w, &self.tr) {
                    put(&mut self.o, &std::mem::take(&mut plain));
                    self.link(&t, &esc(&w));
                } else {
                    plain.push_str(&w);
                }
                continue;
            }
            if c.is_ascii_digit() {
                while i < b.len() && (b[i].is_alphanumeric() || b[i] == '.') {
                    i += 1;
                }
            } else if c == '"' || c == '\'' {
                i += 1;
                while i < b.len() && b[i] != c && b[i] != '\n' {
                    i += if b[i] == '\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
            } else {
                i += 1;
            }
            plain.extend(&b[st..i]);
        }
        put(&mut self.o, &plain);
    }

    fn descriptions(&mut self, ctx: &Ctx, d: &Docs, indent: usize) {
        for (tag, paras) in [
            ("briefdescription", &d.brief),
            ("detaileddescription", &d.detail),
        ] {
            self.line(indent, &format!("<{tag}>"));
            for p in paras {
                self.para(ctx, p);
                self.o.push('\n');
            }
            self.line(indent, &format!("</{tag}>"));
        }
    }

    fn paras(&mut self, ctx: &Ctx, p: &[Para]) {
        for (i, x) in p.iter().enumerate() {
            if i > 0 {
                self.o.push('\n');
            }
            self.para(ctx, x);
        }
        if p.is_empty() {
            self.o.push_str("<para></para>");
        }
    }

    fn para(&mut self, ctx: &Ctx, p: &[Node]) {
        if let [
            Node::Sect {
                level,
                seq,
                title,
                body,
            },
        ] = p
        {
            return self.sect(ctx, (*level, *seq), title, body, 0);
        }
        self.o.push_str("<para>");
        self.nodes(ctx, p);
        self.o.push_str("</para>");
    }

    fn sect(&mut self, ctx: &Ctx, at: (usize, usize), title: &[Node], body: &[Para], outer: usize) {
        let (level, seq) = at;
        let base = if ctx.file.is_some() {
            self.w.xref_base[self.file]
                .get(HEADINGS)
                .copied()
                .unwrap_or(0)
        } else {
            0
        };
        let id = format!("{}_1autotoc_md{}", self.host, base + seq - 1);
        // A level that was skipped gets a section without a title.
        for l in outer + 1..level {
            let _ = writeln!(self.o, "<sect{l} id=\"{id}_1s{l}\">");
        }
        let _ = write!(self.o, "<sect{level} id=\"{id}\">\n<title>");
        self.nodes(ctx, title);
        self.o.push_str("</title>");
        for (i, p) in body.iter().enumerate() {
            if i > 0 {
                self.o.push('\n');
            }
            match &p[..] {
                [
                    Node::Sect {
                        level: l,
                        seq,
                        title,
                        body,
                    },
                ] => self.sect(ctx, (*l, *seq), title, body, level),
                _ => self.para(ctx, p),
            }
        }
        for l in (outer + 1..=level).rev() {
            let _ = write!(self.o, "\n</sect{l}>");
        }
    }

    fn nodes(&mut self, ctx: &Ctx, ns: &[Node]) {
        for n in ns {
            self.node(ctx, n);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn node(&mut self, ctx: &Ctx, n: &Node) {
        match n {
            Node::Sect {
                level,
                seq,
                title,
                body,
            } => self.sect(ctx, (*level, *seq), title, body, 0),
            Node::Text(t) => self.o.push_str(&esc(t)),
            Node::Word { text, any } => match self.w.word(ctx, text, *any, &self.tr) {
                Some(t) => {
                    let shown = t.title.clone().unwrap_or_else(|| {
                        text.trim_start_matches('#')
                            .trim_start_matches("::")
                            .to_string()
                    });
                    self.link(&t, &esc(&shown));
                }
                None => self.o.push_str(&esc(text)),
            },
            Node::Styled(s, kids) => {
                let tag = match s {
                    Style::Bold => "bold",
                    Style::Emphasis => "emphasis",
                    Style::Code => "computeroutput",
                    Style::Strike => "strike",
                    Style::Sub => "subscript",
                    Style::Sup => "superscript",
                    Style::Underline => "underline",
                    Style::Small => "small",
                };
                let _ = write!(self.o, "<{tag}>");
                self.nodes(ctx, kids);
                let _ = write!(self.o, "</{tag}>");
            }
            Node::Url(u, kids) => {
                let _ = write!(self.o, "<ulink url=\"{}\">", esc(u));
                self.nodes(ctx, kids);
                self.o.push_str("</ulink>");
            }
            Node::Ref { target, text, line } => {
                if let Some(t) = self.w.reference(ctx, target, &self.tr) {
                    let kind = if t.member { "member" } else { "compound" };
                    let _ = write!(self.o, "<ref refid=\"{}\" kindref=\"{kind}\">", t.refid);
                    match text {
                        Some(k) => self.nodes(ctx, k),
                        None => {
                            let s = t.title.as_deref().unwrap_or(target);
                            self.o.push_str(&esc(s));
                        }
                    }
                    self.o.push_str("</ref>");
                } else if let Some(k) = text
                    && target.contains(['/', '.', '#'])
                {
                    // A Markdown link to something outside the C sources.
                    let _ = write!(self.o, "<ulink url=\"{}\">", esc(target));
                    self.nodes(ctx, k);
                    self.o.push_str("</ulink>");
                } else {
                    let shown = &self.w.files[self.file].facts.shown;
                    self.warnings.push(format!(
                        "{shown}:{line}: unable to resolve reference to `{target}`"
                    ));
                    match text {
                        Some(k) => self.nodes(ctx, k),
                        None => self.o.push_str(&esc(target)),
                    }
                }
            }
            Node::Break => self.o.push_str("<linebreak/>\n"),
            Node::Ndash => self.o.push_str("<ndash/>"),
            Node::Mdash => self.o.push_str("<mdash/>"),
            Node::Rule => self.o.push_str("<hruler/>\n"),
            Node::Anchor(a) => {
                let _ = write!(self.o, "<anchor id=\"{}\"/>", esc(a));
            }
            Node::Verbatim(t) => {
                let _ = write!(self.o, "<verbatim>{}</verbatim> ", esc(t));
            }
            Node::Quote(p) => {
                self.o.push_str("<blockquote>");
                self.paras(ctx, p);
                self.o.push_str("\n</blockquote>");
            }
            Node::List { ordered, items } => {
                let tag = if *ordered {
                    "orderedlist"
                } else {
                    "itemizedlist"
                };
                let _ = writeln!(self.o, "<{tag}>");
                for i in items {
                    self.o.push_str("<listitem>");
                    self.paras(ctx, i);
                    self.o.push_str("\n</listitem>");
                }
                let _ = writeln!(self.o, "</{tag}>");
            }
            Node::Code { text, lang } => {
                self.o.push_str("<programlisting");
                if let Some(l) = lang {
                    let _ = write!(self.o, " filename=\"{}\"", esc(l));
                }
                self.o.push('>');
                for l in text.split('\n') {
                    self.o.push_str("<codeline>");
                    if !l.is_empty() {
                        self.o.push_str("<highlight class=\"normal\">");
                        self.code(ctx, l, true);
                        self.o.push_str("</highlight>");
                    }
                    self.o.push_str("</codeline>\n");
                }
                self.o.push_str("</programlisting> ");
            }
            Node::Params { kind, items } => {
                let _ = write!(self.o, "<parameterlist kind=\"{kind}\">");
                for i in items {
                    self.o.push_str("<parameteritem>\n<parameternamelist>\n");
                    for (n, d) in &i.names {
                        self.o.push_str("<parametername");
                        if let Some(d) = d {
                            let _ = write!(self.o, " direction=\"{d}\"");
                        }
                        self.o.push('>');
                        // A return value may be a documented constant.
                        match (kind == "retval")
                            .then(|| self.w.word(ctx, n, true, &self.tr))
                            .flatten()
                        {
                            Some(t) => self.link(&t, &esc(n)),
                            None => self.o.push_str(&esc(n)),
                        }
                        self.o.push_str("</parametername>\n");
                    }
                    self.o
                        .push_str("</parameternamelist>\n<parameterdescription>\n");
                    self.paras(ctx, &i.body);
                    self.o
                        .push_str("\n</parameterdescription>\n</parameteritem>\n");
                }
                self.o.push_str("</parameterlist>\n");
            }
            Node::Section { kind, title, body } => {
                let _ = write!(self.o, "<simplesect kind=\"{kind}\">");
                if let Some(t) = title {
                    let _ = write!(self.o, "<title>{}</title>", esc(t));
                }
                self.paras(ctx, body);
                self.o.push_str("\n</simplesect>\n");
            }
            Node::Xref { key, seq, body } => {
                let base = if ctx.file.is_some() {
                    self.w.xref_base[self.file].get(key).copied().unwrap_or(0)
                } else {
                    0
                };
                let _ = write!(
                    self.o,
                    "<xrefsect id=\"{key}_1_{key}{:06}\"><xreftitle>{}</xreftitle><xrefdescription>",
                    base + seq,
                    xref_title(key)
                );
                self.paras(ctx, body);
                self.o.push_str("\n</xrefdescription></xrefsect>");
            }
        }
    }

    fn member(&mut self, i: usize) {
        let n = &self.w.members[i];
        let m = n.m;
        let outer = std::mem::replace(&mut self.file, n.file);
        let owner = m.scope.map(|s| &self.w.files[n.file].facts.compounds[s]);
        let scope = owner.map(|c| c.name.clone());
        let ctx = self.ctx(scope.clone(), None);
        let code_ctx = self.ctx(scope.clone(), Some(m.name.clone()));
        let st = yes(m.is_static);
        let attrs = match m.kind {
            MemberKind::Function => format!(
                " static=\"{st}\"{} const=\"no\" explicit=\"no\" inline=\"{}\" virt=\"non-virtual\"",
                if m.is_extern { " extern=\"yes\"" } else { "" },
                yes(m.is_inline)
            ),
            MemberKind::Variable => format!(
                " static=\"{st}\"{} mutable=\"no\"",
                if m.is_extern { " extern=\"yes\"" } else { "" }
            ),
            MemberKind::Enum => format!(" static=\"{st}\" strong=\"no\""),
            _ => format!(" static=\"{st}\""),
        };
        self.line(
            6,
            &format!(
                "<memberdef kind=\"{}\" id=\"{}\" prot=\"public\"{attrs}>",
                m.kind.xml(),
                n.refid
            ),
        );
        if m.kind != MemberKind::Define {
            self.o.push_str("        <type>");
            let type_ctx = Ctx {
                typedef: m.kind == MemberKind::Typedef,
                ..code_ctx.clone()
            };
            self.code(&type_ctx, &m.ty, false);
            self.o.push_str("</type>\n");
        }
        if !matches!(m.kind, MemberKind::Define | MemberKind::Enum) {
            self.line(
                8,
                &format!("<definition>{}</definition>", esc(&m.definition)),
            );
            self.line(8, &format!("<argsstring>{}</argsstring>", esc(&m.args)));
        }
        self.line(8, &format!("<name>{}</name>", esc(&m.name)));
        if let Some(c) = owner {
            let mut path = m.name.clone();
            let mut up = Some(c);
            while let Some(c) = up {
                let own = c.shown.rsplit("::").next().unwrap_or("");
                path = format!("{own}::{path}");
                up = c.parent.map(|p| &self.w.files[n.file].facts.compounds[p]);
            }
            self.line(8, &format!("<qualifiedname>{}</qualifiedname>", esc(&path)));
        }
        if let Some(b) = &m.bitfield {
            self.line(8, &format!("<bitfield>{}</bitfield>", esc(b)));
        }
        for v in 0..m.values.len() {
            self.enum_value(&ctx, i, v);
        }
        match m.kind {
            MemberKind::Define => {
                for p in &m.params {
                    match &p.name {
                        Some(n) => {
                            let s = format!("<param><defname>{}</defname></param>", esc(n));
                            self.line(8, &s);
                        }
                        None => self.line(8, "<param></param>"),
                    }
                }
            }
            MemberKind::Function => {
                for p in &m.params {
                    self.line(8, "<param>");
                    self.o.push_str("          <type>");
                    self.code(&code_ctx, &p.ty, false);
                    self.o.push_str("</type>\n");
                    if let Some(n) = &p.name {
                        self.line(10, &format!("<declname>{}</declname>", esc(n)));
                    }
                    if let Some(a) = &p.array {
                        self.line(10, &format!("<array>{}</array>", esc(a)));
                    }
                    if !p.docs.is_empty() {
                        self.o.push_str("          <briefdescription>");
                        self.paras(&ctx, &p.docs);
                        self.o.push_str("\n</briefdescription>\n");
                    }
                    self.line(8, "</param>");
                }
            }
            _ => {}
        }
        // MAX_INITIALIZER_LINES: longer values are left out.
        if let Some(init) = m.init.as_ref().filter(|i| i.matches('\n').count() < 30) {
            self.o.push_str("        <initializer>");
            self.code(&code_ctx, init, false);
            self.o.push_str("</initializer>\n");
        }
        self.descriptions(&ctx, &m.docs, 8);
        self.line(8, "<inbodydescription>");
        self.line(8, "</inbodydescription>");
        let mut loc = m.loc.clone();
        if owner.is_some_and(|c| c.name.contains('@')) {
            loc.body = None; // Doxygen omits it inside unnamed structs
        }
        self.location(&loc, 8);
        self.line(6, "</memberdef>");
        self.file = outer;
    }

    fn location(&mut self, l: &Loc, indent: usize) {
        let f = esc(&self.w.files[self.file].facts.shown);
        let mut s = format!(
            "<location file=\"{f}\" line=\"{}\" column=\"{}\"",
            l.line, l.col
        );
        if let Some((a, b)) = l.body {
            let _ = write!(s, " bodyfile=\"{f}\" bodystart=\"{a}\" bodyend=\"{b}\"");
        }
        if l.declaration {
            let _ = write!(
                s,
                " declfile=\"{f}\" declline=\"{}\" declcolumn=\"{}\"",
                l.line, l.col
            );
        }
        s.push_str("/>");
        self.line(indent, &s);
    }

    fn enum_value(&mut self, ctx: &Ctx, i: usize, k: usize) {
        let v = &self.w.members[i].m.values[k];
        let id = self.w.value_refid(i, k);
        self.line(8, &format!("<enumvalue id=\"{id}\" prot=\"public\">"));
        self.line(10, &format!("<name>{}</name>", esc(&v.name)));
        if let Some(init) = &v.init {
            self.line(10, &format!("<initializer>{}</initializer>", esc(init)));
        }
        self.descriptions(ctx, &v.docs, 10);
        self.line(8, "</enumvalue>");
    }

    /// `here` is the group whose page this is. Members that live on another
    /// page appear as references.
    fn sections(&mut self, list: Vec<Section>, here: Option<usize>, file_page: bool) {
        for s in list {
            self.line(4, &format!("<sectiondef kind=\"{}\">", s.kind));
            if let Some(g) = s.header {
                let first = &self.w.members[s.members[0]];
                let mg = &self.w.files[first.file].facts.member_groups[g];
                if !mg.header.is_empty() {
                    self.line(6, &format!("<header>{}</header>", esc(&mg.header)));
                }
                if !mg.body.is_empty() {
                    let ctx = Ctx {
                        file: Some(first.file),
                        ..Ctx::default()
                    };
                    let outer = std::mem::replace(&mut self.file, first.file);
                    self.o.push_str("      <description>");
                    self.paras(&ctx, &mg.body);
                    self.o.push_str("\n</description>\n");
                    self.file = outer;
                }
            }
            for i in s.members {
                let n = &self.w.members[i];
                if file_page && n.group.is_some() && n.group != here {
                    self.line(
                        6,
                        &format!(
                            "<member refid=\"{}\" kind=\"{}\"><name>{}</name></member>",
                            n.refid,
                            n.m.kind.xml(),
                            esc(&n.m.name)
                        ),
                    );
                } else {
                    self.member(i);
                }
            }
            self.line(4, "</sectiondef>");
        }
    }

    fn inner_classes(&mut self, ix: &[usize]) {
        for &k in ix {
            let c = &self.w.compounds[k];
            self.line(
                4,
                &format!(
                    "<innerclass refid=\"{}\" prot=\"public\">{}</innerclass>",
                    c.refid,
                    esc(&c.c.shown)
                ),
            );
        }
    }

    fn compound(&mut self, i: usize) {
        let c = &self.w.compounds[i];
        self.file = c.file;
        let f = &self.w.files[c.file];
        self.line(
            2,
            &format!(
                "<compounddef id=\"{}\" kind=\"{}\" language=\"C++\" prot=\"public\">",
                c.refid,
                c.c.kind.xml()
            ),
        );
        self.line(
            4,
            &format!("<compoundname>{}</compoundname>", esc(&c.c.shown)),
        );
        if self.w.shows_header(i) {
            let inc = self.w.include_name(c.file);
            self.line(
                4,
                &format!(
                    "<includes refid=\"{}\" local=\"no\">{}</includes>",
                    f.refid,
                    esc(&inc)
                ),
            );
        }
        self.inner_classes(&c.inner);
        self.sections(struct_sections(self.w, &c.members), None, false);
        let ctx = self.ctx(Some(c.c.name.clone()), None);
        let own = heading_host(self.w, i).map(|h| std::mem::replace(&mut self.host, h.to_string()));
        self.descriptions(&ctx, &c.c.docs, 4);
        if let Some(h) = own {
            self.host = h;
        }
        self.location(&c.c.loc, 4);
        if !c.members.is_empty() {
            self.line(4, "<listofallmembers>");
            let mut all: Vec<(String, String, String)> = Vec::new();
            for &m in &c.members {
                let n = &self.w.members[m];
                if n.m.name.starts_with('@') {
                    continue; // its own members are listed instead
                }
                all.push((n.m.name.clone(), n.refid.clone(), c.c.shown.clone()));
                for (k, v) in n.m.values.iter().enumerate() {
                    all.push((v.name.clone(), self.w.value_refid(m, k), c.c.shown.clone()));
                }
            }
            all.sort_by_key(|x| x.0.to_lowercase());
            for (name, id, scope) in all {
                self.line(
                    6,
                    &format!(
                        "<member refid=\"{id}\" prot=\"public\" virt=\"non-virtual\"><scope>{}</scope><name>{}</name></member>",
                        esc(&scope),
                        esc(&name)
                    ),
                );
            }
            self.line(4, "</listofallmembers>");
        }
        self.line(2, "</compounddef>");
    }

    fn file(&mut self, i: usize) {
        self.file = i;
        let f = &self.w.files[i];
        self.line(
            2,
            &format!(
                "<compounddef id=\"{}\" kind=\"file\" language=\"C++\">",
                f.refid
            ),
        );
        self.line(4, &format!("<compoundname>{}</compoundname>", esc(&f.base)));
        for (text, local, t) in &f.includes {
            let r = t.map_or(String::new(), |t| {
                format!("refid=\"{}\" ", self.w.files[t].refid)
            });
            self.line(
                4,
                &format!(
                    "<includes {r}local=\"{}\">{}</includes>",
                    yes(*local),
                    esc(text)
                ),
            );
        }
        for &(t, local) in &f.included_by {
            let b = &self.w.files[t];
            self.line(
                4,
                &format!(
                    "<includedby refid=\"{}\" local=\"{}\">{}</includedby>",
                    b.refid,
                    yes(local),
                    esc(&b.facts.shown)
                ),
            );
        }
        let inner: Vec<usize> = compounds_of(self.w, i).collect();
        self.inner_classes(&inner);
        self.sections(
            sections(self.w, &self.w.file_members[i], FILE_KINDS),
            None,
            true,
        );
        let mut docs = Docs::default();
        for (_, d) in self.w.file_docs(i) {
            crate::extract::merge_docs(&mut docs, d.clone());
        }
        let ctx = self.ctx(None, None);
        self.descriptions(&ctx, &docs, 4);
        self.line(4, &format!("<location file=\"{}\"/>", esc(&f.facts.shown)));
        self.line(2, "</compounddef>");
    }

    fn group(&mut self, i: usize) {
        let g = &self.w.groups[i];
        self.file = g.files.first().copied().unwrap_or(0);
        self.line(
            2,
            &format!("<compounddef id=\"{}\" kind=\"group\">", g.refid),
        );
        self.line(4, &format!("<compoundname>{}</compoundname>", esc(&g.name)));
        self.line(4, &format!("<title>{}</title>", esc(&g.title)));
        self.inner_classes(&g.compounds);
        for &k in &g.children {
            let c = &self.w.groups[k];
            self.line(
                4,
                &format!(
                    "<innergroup refid=\"{}\">{}</innergroup>",
                    c.refid,
                    esc(&c.title)
                ),
            );
        }
        self.sections(sections(self.w, &g.members, GROUP_KINDS), Some(i), false);
        // No file context: the text may come from several files.
        self.descriptions(&Ctx::default(), &g.docs, 4);
        self.line(2, "</compounddef>");
    }

    fn page(&mut self, key: &str) {
        self.line(2, &format!("<compounddef id=\"{key}\" kind=\"page\">"));
        self.line(4, &format!("<compoundname>{key}</compoundname>"));
        self.line(4, &format!("<title>{}</title>", page_title(key)));
        self.line(4, "<briefdescription>");
        self.line(4, "</briefdescription>");
        self.line(4, "<detaileddescription>");
        self.o.push_str("<para><variablelist>\n");
        let mut entries: Vec<_> = self
            .w
            .xrefs(key)
            .into_iter()
            .map(|e| (owner_title(self.w, e.owner), e))
            .collect();
        entries.sort_by_key(|(t, e)| (t.2.to_lowercase(), e.number));
        let mut last: Option<String> = None;
        for ((id, word, name, args, this), e) in entries {
            if last.as_ref() != Some(&id) {
                if last.is_some() {
                    self.o.push_str("</listitem>\n");
                }
                let member = matches!(e.owner, Owner::Member(_) | Owner::Value(..));
                let _ = write!(self.o, "<varlistentry><term>{word} ");
                let t = Target {
                    refid: id.clone(),
                    member,
                    title: None,
                };
                self.link(&t, &esc(&name));
                self.o.push(' ');
                let ctx = Ctx {
                    this: Some(this),
                    ..Ctx::default()
                };
                self.code(&ctx, &args, false);
                self.o.push_str("</term></varlistentry>\n<listitem>");
                last = Some(id);
            }
            let _ = write!(
                self.o,
                "<para><anchor id=\"{key}_1_{key}{:06}\"/>",
                e.number
            );
            for (n, p) in e.body.iter().enumerate() {
                if n > 0 {
                    self.o.push_str("</para>\n<para>");
                }
                let scope = match e.owner {
                    Owner::Member(i) => {
                        let n = &self.w.members[i];
                        n.m.scope
                            .map(|s| self.w.files[n.file].facts.compounds[s].name.clone())
                    }
                    Owner::Compound(i) => Some(self.w.compounds[i].c.name.clone()),
                    _ => None,
                };
                let ctx = Ctx {
                    scope,
                    ..Ctx::default()
                };
                self.nodes(&ctx, p);
            }
            self.o.push_str("</para>\n");
        }
        self.o.push_str("</listitem>\n</variablelist>\n</para>\n");
        self.line(4, "</detaileddescription>");
        self.line(4, &format!("<location file=\"{key}\"/>"));
        self.line(2, "</compounddef>");
    }

    fn dir(&mut self, i: usize) {
        let d = &self.w.dirs[i];
        self.line(2, &format!("<compounddef id=\"{}\" kind=\"dir\">", d.refid));
        self.line(4, &format!("<compoundname>{}</compoundname>", esc(&d.path)));
        for &k in &d.dirs {
            let s = &self.w.dirs[k];
            self.line(
                4,
                &format!(
                    "<innerdir refid=\"{}\">{}</innerdir>",
                    s.refid,
                    esc(&s.path)
                ),
            );
        }
        for &k in &d.files {
            let f = &self.w.files[k];
            self.line(
                4,
                &format!(
                    "<innerfile refid=\"{}\">{}</innerfile>",
                    f.refid,
                    esc(&f.base)
                ),
            );
        }
        self.descriptions(&Ctx::default(), &Docs::default(), 4);
        self.line(4, &format!("<location file=\"{}/\"/>", esc(&d.path)));
        self.line(2, "</compounddef>");
    }

    fn index(&mut self) {
        let _ = writeln!(
            self.o,
            "<doxygenindex xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:noNamespaceSchemaLocation=\"index.xsd\" version=\"{DOXYGEN_VERSION}\" xml:lang=\"en-US\">"
        );
        for u in units(self.w) {
            let (kind, name, members) = match u {
                Unit::Compound(i) => {
                    let c = &self.w.compounds[i];
                    (
                        c.c.kind.xml(),
                        c.c.shown.clone(),
                        struct_sections(self.w, &c.members),
                    )
                }
                Unit::File(i) => (
                    "file",
                    self.w.files[i].base.clone(),
                    sections(self.w, &self.w.file_members[i], FILE_KINDS),
                ),
                Unit::Group(i) => (
                    "group",
                    self.w.groups[i].name.clone(),
                    sections(self.w, &self.w.groups[i].members, GROUP_KINDS),
                ),
                Unit::Page(k) => ("page", XREF_KEYS[k].to_string(), Vec::new()),
                Unit::Dir(i) => ("dir", self.w.dirs[i].path.clone(), Vec::new()),
                Unit::Index => continue,
            };
            let id = refid(self.w, u);
            self.line(
                2,
                &format!(
                    "<compound refid=\"{id}\" kind=\"{kind}\"><name>{}</name>",
                    esc(&name)
                ),
            );
            for i in members.into_iter().flat_map(|s| s.members) {
                let n = &self.w.members[i];
                self.line(
                    4,
                    &format!(
                        "<member refid=\"{}\" kind=\"{}\"><name>{}</name></member>",
                        n.refid,
                        n.m.kind.xml(),
                        esc(&n.m.name)
                    ),
                );
                // Values of an enum in a group are listed under the group only.
                let values = !(kind == "file" && n.group.is_some());
                for (k, v) in n.m.values.iter().enumerate().filter(|_| values) {
                    let id = self.w.value_refid(i, k);
                    self.line(
                        4,
                        &format!(
                            "<member refid=\"{id}\" kind=\"enumvalue\"><name>{}</name></member>",
                            esc(&v.name)
                        ),
                    );
                }
            }
            self.line(2, "</compound>");
        }
        self.o.push_str("</doxygenindex>\n");
    }
}
