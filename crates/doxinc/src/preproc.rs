//! C preprocessor for documentation extraction.
//!
//! The output keeps comments and has exactly one line per source line, so a
//! position in it is a position in the file. Directives are blanked; the
//! `#define`s are reported separately. Included files contribute only their
//! directives: that is all of theirs that can change the including file, and it
//! is what the cache keys on (see [`Skeleton::hash`]).

use crate::config::Config;
use crate::discover::norm;
use crate::md5;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Macro {
    params: Option<Vec<String>>,
    variadic: bool,
    body: Vec<Tok>,
    predefined: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Id(String),
    Num(String),
    Str(String),
    Ws(String),
    Comment(String),
    P(char),
}

impl Tok {
    fn text(&self) -> std::borrow::Cow<'_, str> {
        match self {
            Tok::Id(s) | Tok::Num(s) | Tok::Str(s) | Tok::Ws(s) | Tok::Comment(s) => {
                s.as_str().into()
            }
            Tok::P(c) => c.to_string().into(),
        }
    }
}

/// One `#define` in the file itself.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Define {
    pub name: String,
    pub params: Option<Vec<String>>,
    pub body: String,
    pub line: usize,
    pub col: usize,
    pub end_line: usize,
    /// Byte offset of the directive in the preprocessed text.
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Include {
    pub spec: String,
    pub local: bool,
    pub resolved: Option<String>,
}

#[derive(Debug, Default)]
pub struct Output {
    pub text: String,
    pub defines: Vec<Define>,
    pub includes: Vec<Include>,
    /// Every transitively included file, with the hash of its directives.
    pub deps: BTreeMap<String, String>,
    /// Paths that were looked for and absent. Creating one invalidates the file.
    pub misses: BTreeSet<String>,
    /// Includes looked up among the inputs, with the input found.
    pub tails: BTreeMap<String, Option<String>>,
    pub errors: Vec<(usize, String)>,
}

#[derive(Debug)]
struct Directive {
    line: usize,
    name: String,
    rest: String,
}

/// The directives of a file, comments removed, continuations joined.
#[derive(Debug)]
pub struct Skeleton {
    directives: Vec<Directive>,
    pub hash: String,
}

fn is_id_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}
fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn lex(s: &str) -> Vec<Tok> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let take = |a: usize, b: usize| c[a..b].iter().collect::<String>();
    while i < c.len() {
        let st = i;
        let ch = c[i];
        if ch.is_whitespace() {
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
            out.push(Tok::Ws(take(st, i)));
        } else if ch == '/' && c.get(i + 1) == Some(&'*') {
            i += 2;
            while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i = (i + 2).min(c.len());
            out.push(Tok::Comment(take(st, i)));
        } else if ch == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            out.push(Tok::Comment(take(st, i)));
        } else if ch == '"' || ch == '\'' {
            i += 1;
            while i < c.len() && c[i] != ch && c[i] != '\n' {
                i += if c[i] == '\\' { 2 } else { 1 };
            }
            i = (i + 1).min(c.len());
            out.push(Tok::Str(take(st, i)));
        } else if is_id_start(ch) {
            while i < c.len() && is_id(c[i]) {
                i += 1;
            }
            out.push(Tok::Id(take(st, i)));
        } else if ch.is_ascii_digit() {
            while i < c.len() && (is_id(c[i]) || c[i] == '.') {
                i += 1;
            }
            out.push(Tok::Num(take(st, i)));
        } else {
            i += 1;
            out.push(Tok::P(ch));
        }
    }
    out
}

fn strip_comments(s: &str) -> String {
    lex(s)
        .iter()
        .map(|t| match t {
            Tok::Comment(_) => " ".into(),
            t => t.text(),
        })
        .collect()
}

/// Walks source text one line or directive at a time.
struct Cursor<'a> {
    s: &'a str,
    pos: usize,
    line: usize,
    /// Line of a comment that never ends.
    unclosed: Option<usize>,
}

enum Piece<'a> {
    /// Raw directive text including the `#`, continuations and any comment that
    /// starts on its last line.
    Directive(&'a str),
    /// One line of ordinary text, or several when a comment spans them.
    Text(&'a str),
}

impl<'a> Cursor<'a> {
    fn next(&mut self) -> Option<(usize, Piece<'a>)> {
        if self.pos >= self.s.len() {
            return None;
        }
        let b = self.s.as_bytes();
        let start = self.pos;
        let line = self.line;
        let mut i = start;
        while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
            i += 1;
        }
        let directive = b.get(i) == Some(&b'#');
        // Find the end of this piece: the first newline outside a comment, and
        // for directives outside a continuation.
        let mut quote = 0u8;
        while i < b.len() {
            match b[i] {
                b'\n' if directive && i > start && b[i - 1] == b'\\' => {
                    quote = 0;
                }
                b'\n' => break,
                b'"' | b'\'' if quote == 0 => quote = b[i],
                q if quote != 0 && q == quote => quote = 0,
                b'\\' if quote != 0 && b.get(i + 1) != Some(&b'\n') => i += 1,
                b'/' if quote == 0 && b.get(i + 1) == Some(&b'*') => {
                    let open = i;
                    i += 2;
                    while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                        i += 1;
                    }
                    if i >= b.len() {
                        self.unclosed = Some(line + self.s[start..open].matches('\n').count());
                    }
                    i += 1;
                }
                b'/' if quote == 0 && b.get(i + 1) == Some(&b'/') => {
                    while i + 1 < b.len() && b[i + 1] != b'\n' {
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let end = (i + 1).min(b.len());
        let piece = &self.s[start..end];
        self.pos = end;
        self.line += piece.bytes().filter(|&c| c == b'\n').count();
        Some((
            line,
            if directive {
                Piece::Directive(piece)
            } else {
                Piece::Text(piece)
            },
        ))
    }
}

fn split_directive(raw: &str) -> (String, String) {
    let joined = strip_comments(&raw.replace("\\\n", " "));
    let body = joined.trim_start().trim_start_matches('#').trim_start();
    let n = body.find(|c: char| !is_id(c)).unwrap_or(body.len());
    (body[..n].to_string(), body[n..].trim().to_string())
}

impl Skeleton {
    pub fn new(text: &str) -> Skeleton {
        let mut cur = Cursor {
            s: text,
            pos: 0,
            line: 1,
            unclosed: None,
        };
        let mut directives = Vec::new();
        let mut key = String::new();
        while let Some((line, piece)) = cur.next() {
            if let Piece::Directive(raw) = piece {
                let (name, rest) = split_directive(raw);
                key.push_str(&name);
                key.push('\u{1f}');
                for t in lex(&rest) {
                    match t {
                        Tok::Ws(_) => key.push(' '),
                        t => key.push_str(&t.text()),
                    }
                }
                key.push('\n');
                directives.push(Directive { line, name, rest });
            }
        }
        Skeleton {
            directives,
            hash: md5::hex(key.as_bytes()),
        }
    }

    /// Macro definitions by name, used to say which macro changed.
    pub fn macros(&self) -> BTreeMap<String, String> {
        let mut m: BTreeMap<String, String> = BTreeMap::new();
        for d in self.directives.iter().filter(|d| d.name == "define") {
            let n = d.rest.find(|c: char| !is_id(c)).unwrap_or(d.rest.len());
            let e = m.entry(d.rest[..n].to_string()).or_default();
            e.push_str(&d.rest[n..]);
            e.push('\n');
        }
        m
    }
}

/// Source files read once per run, shared between threads.
#[derive(Default)]
pub struct Sources {
    skeletons: Mutex<HashMap<String, Option<Arc<Skeleton>>>>,
    /// Input files by the last parts of their path; `None` if ambiguous.
    tails: HashMap<String, Option<String>>,
}

impl Sources {
    pub fn new<'a>(inputs: impl Iterator<Item = &'a str>) -> Self {
        let mut tails = HashMap::new();
        for abs in inputs {
            let s = fold(abs).replace('\\', "/");
            for (k, _) in s.match_indices('/') {
                tails
                    .entry(s[k + 1..].to_string())
                    .and_modify(|v| *v = None)
                    .or_insert_with(|| Some(abs.to_string()));
            }
        }
        Self {
            tails,
            ..Self::default()
        }
    }

    pub fn by_tail(&self, spec: &str) -> Option<String> {
        self.tails.get(&fold(spec)).cloned().flatten()
    }

    pub fn skeleton(&self, path: &str) -> Option<Arc<Skeleton>> {
        if let Some(s) = self.skeletons.lock().unwrap().get(path) {
            return s.clone();
        }
        let sk = std::fs::read(path)
            .ok()
            .map(|b| Arc::new(Skeleton::new(&clean(&String::from_utf8_lossy(&b)))));
        self.skeletons
            .lock()
            .unwrap()
            .insert(path.to_string(), sk.clone());
        sk
    }
}

/// File names are the same regardless of case on Windows.
pub fn fold(s: &str) -> String {
    if cfg!(windows) {
        s.to_lowercase()
    } else {
        s.to_string()
    }
}

/// Normalise line endings and drop a byte order mark.
pub fn clean(s: &str) -> String {
    s.trim_start_matches('\u{feff}').replace("\r\n", "\n")
}

struct Pp<'a> {
    cfg: &'a Config,
    src: &'a Sources,
    macros: HashMap<String, Macro>,
    once: BTreeSet<String>,
    /// The files whose includes led to the current one.
    stack: Vec<String>,
    opened: usize,
    out: Output,
}

/// Headers without guards that include each other can multiply without end.
const MAX_INCLUDES: usize = 100_000;

#[derive(Clone, Copy)]
struct Cond {
    active: bool,
    taken: bool,
    parent: bool,
    line: usize,
}

fn parse_define(rest: &str) -> Option<(String, Macro)> {
    let n = rest.find(|c: char| !is_id(c)).unwrap_or(rest.len());
    if n == 0 {
        return None;
    }
    let name = rest[..n].to_string();
    let tail = &rest[n..];
    let (params, body) = if let Some(t) = tail.strip_prefix('(') {
        let close = t.find(')')?;
        let ps: Vec<String> = t[..close]
            .split(',')
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect();
        (Some(ps), &t[close + 1..])
    } else {
        (None, tail)
    };
    let variadic = params
        .as_ref()
        .and_then(|p| p.last())
        .is_some_and(|p| p.ends_with("..."));
    Some((
        name,
        Macro {
            params,
            variadic,
            body: lex(body.trim())
                .into_iter()
                .map(|t| match t {
                    Tok::Comment(_) => Tok::Ws(" ".into()),
                    t => t,
                })
                .collect(),
            predefined: false,
        },
    ))
}

impl Pp<'_> {
    fn define(&mut self, rest: &str) {
        if let Some((name, m)) = parse_define(rest)
            && !self.macros.get(&name).is_some_and(|m| m.predefined)
        {
            self.macros.insert(name, m);
        }
    }

    fn undef(&mut self, rest: &str) {
        let name = rest.split_whitespace().next().unwrap_or("");
        if !self.macros.get(name).is_some_and(|m| m.predefined) {
            self.macros.remove(name);
        }
    }

    fn resolve(&mut self, spec: &str, local: bool, from: &str) -> Option<String> {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if local && let Some(d) = Path::new(from).parent() {
            dirs.push(d.to_path_buf());
        }
        dirs.extend(self.cfg.include_path.iter().map(|p| self.cfg.base.join(p)));
        for d in dirs {
            let p = norm(&d.join(spec));
            if self.src.skeleton(&p).is_some() {
                return Some(p);
            }
            self.out.misses.insert(p);
        }
        // Doxygen also takes an input file if only one path ends in `spec`.
        let found = self.src.by_tail(spec);
        self.out.tails.insert(spec.to_string(), found.clone());
        found
    }

    fn include(&mut self, path: &str, depth: usize) {
        if self.opened >= MAX_INCLUDES || self.once.contains(path) {
            return;
        }
        self.opened += 1;
        let Some(sk) = self.src.skeleton(path) else {
            return;
        };
        self.out.deps.insert(path.to_string(), sk.hash.clone());
        let mut conds: Vec<Cond> = Vec::new();
        for d in &sk.directives {
            self.directive(&d.name, &d.rest, d.line, path, &mut conds, depth);
        }
    }

    fn include_target(rest: &str) -> Option<(String, bool)> {
        if let Some(r) = rest.strip_prefix('"') {
            return Some((r[..r.find('"')?].to_string(), true));
        }
        let r = rest.strip_prefix('<')?;
        Some((r[..r.find('>')?].to_string(), false))
    }

    /// Apply a directive. Returns the include it resolved, for the file's own list.
    fn directive(
        &mut self,
        name: &str,
        rest: &str,
        line: usize,
        file: &str,
        conds: &mut Vec<Cond>,
        depth: usize,
    ) -> Option<Include> {
        let active = conds.last().is_none_or(|c| c.active);
        match name {
            "if" | "ifdef" | "ifndef" => {
                let v = active
                    && match name {
                        "if" => self.eval(rest),
                        "ifdef" => self
                            .macros
                            .contains_key(rest.split_whitespace().next().unwrap_or("")),
                        _ => !self
                            .macros
                            .contains_key(rest.split_whitespace().next().unwrap_or("")),
                    };
                conds.push(Cond {
                    active: v,
                    taken: v,
                    parent: active,
                    line,
                });
            }
            "elif" | "else" => {
                let Some(c) = conds.last().copied() else {
                    self.stray(name, line, depth);
                    return None;
                };
                let v = c.parent && !c.taken && (name == "else" || self.eval(rest));
                let top = conds.last_mut().expect("checked above");
                top.active = v;
                top.taken |= v;
            }
            "endif" => {
                if conds.pop().is_none() {
                    self.stray(name, line, depth);
                }
            }
            _ if !active => {}
            "define" => self.define(rest),
            "undef" => self.undef(rest),
            "pragma" if rest.trim() == "once" => {
                self.once.insert(file.to_string());
            }
            "include" => {
                let (spec, local) = Self::include_target(rest).or_else(|| {
                    let e = self.expand_str(rest);
                    Self::include_target(e.trim())
                })?;
                let resolved = self.resolve(&spec, local, file);
                // Like Doxygen, do not reopen a file that is still being read.
                if let Some(p) = &resolved
                    && !self.stack.contains(p)
                {
                    let before = self.opened;
                    self.stack.push(file.to_string());
                    self.include(p, depth + 1);
                    self.stack.pop();
                    if depth == 0 && before < MAX_INCLUDES && self.opened >= MAX_INCLUDES {
                        self.out.errors.push((
                            line,
                            format!("this include opens more than {MAX_INCLUDES} files; add include guards"),
                        ));
                    }
                }
                return Some(Include {
                    spec,
                    local,
                    resolved,
                });
            }
            _ => {}
        }
        None
    }

    fn stray(&mut self, name: &str, line: usize, depth: usize) {
        if depth == 0 {
            self.out
                .errors
                .push((line, format!("`#{name}` without a matching `#if`")));
        }
    }

    /// EXPAND_ONLY_PREDEF also holds in `#if`: there other macros count as 0.
    fn usable(&self, name: &str) -> Option<&Macro> {
        self.macros
            .get(name)
            .filter(|m| m.predefined || !self.cfg.expand_only_predef)
    }

    fn expand_str(&self, s: &str) -> String {
        let mut hide = Vec::new();
        self.expand(&lex(s), true, &mut hide)
            .iter()
            .map(|t| t.text().into_owned())
            .collect()
    }

    fn expand(&self, toks: &[Tok], all: bool, hide: &mut Vec<String>) -> Vec<Tok> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < toks.len() {
            let Tok::Id(name) = &toks[i] else {
                out.push(toks[i].clone());
                i += 1;
                continue;
            };
            if all && name == "defined" {
                // Leave the operand of `defined` alone.
                out.push(toks[i].clone());
                i += 1;
                while i < toks.len() {
                    let done = matches!(toks[i], Tok::Id(_));
                    out.push(toks[i].clone());
                    i += 1;
                    if done {
                        break;
                    }
                }
                continue;
            }
            let m = match self.usable(name) {
                Some(m) if !hide.contains(name) => m,
                _ => {
                    out.push(toks[i].clone());
                    i += 1;
                    continue;
                }
            };
            let mut newlines = 0;
            let body = match &m.params {
                None => {
                    i += 1;
                    paste(m.body.clone())
                }
                Some(params) => {
                    let Some((args, next)) = arguments(toks, i + 1) else {
                        out.push(toks[i].clone());
                        i += 1;
                        continue;
                    };
                    newlines = toks[i..next]
                        .iter()
                        .map(|t| t.text().matches('\n').count())
                        .sum();
                    i = next;
                    let expanded: Vec<Vec<Tok>> =
                        args.iter().map(|a| self.expand(a, all, hide)).collect();
                    substitute(m, params, &args, &expanded)
                }
            };
            hide.push(name.clone());
            let r = self.expand(&body, all, hide);
            hide.pop();
            let have: usize = r.iter().map(|t| t.text().matches('\n').count()).sum();
            // Arguments may already carry their own newlines into the result.
            out.extend(r);
            for _ in have..newlines {
                out.push(Tok::Ws("\n".into()));
            }
        }
        out
    }

    fn eval(&self, s: &str) -> bool {
        let toks: Vec<Tok> = self
            .expand(&lex(s), true, &mut Vec::new())
            .into_iter()
            .filter(|t| !matches!(t, Tok::Ws(_) | Tok::Comment(_)))
            .collect();
        let mut e = Eval {
            t: &toks,
            i: 0,
            macros: &self.macros,
        };
        e.ternary() != 0
    }
}

/// Apply `##` in an object-like body.
fn paste(body: Vec<Tok>) -> Vec<Tok> {
    let mut out: Vec<Tok> = Vec::new();
    let mut it = body.into_iter().peekable();
    while let Some(t) = it.next() {
        if t == Tok::P('#') && it.peek() == Some(&Tok::P('#')) {
            it.next();
            while matches!(out.last(), Some(Tok::Ws(_))) {
                out.pop();
            }
            while matches!(it.peek(), Some(Tok::Ws(_))) {
                it.next();
            }
            if let (Some(a), Some(b)) = (out.pop(), it.next()) {
                out.extend(lex(&format!("{}{}", a.text(), b.text())));
            }
        } else {
            out.push(t);
        }
    }
    out
}

fn arguments(toks: &[Tok], mut i: usize) -> Option<(Vec<Vec<Tok>>, usize)> {
    while matches!(toks.get(i), Some(Tok::Ws(_))) {
        i += 1;
    }
    if toks.get(i) != Some(&Tok::P('(')) {
        return None;
    }
    i += 1;
    let mut depth = 0;
    let mut args = vec![Vec::new()];
    while let Some(t) = toks.get(i) {
        i += 1;
        match t {
            Tok::P('(') => depth += 1,
            Tok::P(')') if depth == 0 => return Some((args, i)),
            Tok::P(')') => depth -= 1,
            Tok::P(',') if depth == 0 => {
                args.push(Vec::new());
                continue;
            }
            _ => {}
        }
        args.last_mut().expect("never empty").push(t.clone());
    }
    None
}

fn trim(t: &[Tok]) -> &[Tok] {
    let ws = |t: &Tok| matches!(t, Tok::Ws(_) | Tok::Comment(_));
    let a = t.iter().position(|x| !ws(x)).unwrap_or(t.len());
    let b = t.iter().rposition(|x| !ws(x)).map_or(a, |p| p + 1);
    &t[a..b]
}

fn substitute(m: &Macro, params: &[String], raw: &[Vec<Tok>], full: &[Vec<Tok>]) -> Vec<Tok> {
    let index = |n: &str| -> Option<usize> {
        if n == "__VA_ARGS__" && m.variadic {
            return Some(params.len() - 1);
        }
        params.iter().position(|p| p.trim_end_matches("...") == n)
    };
    let get = |src: &[Vec<Tok>], k: usize| -> Vec<Tok> {
        if m.variadic && k == params.len() - 1 {
            src.iter()
                .skip(k)
                .map(|a| trim(a).to_vec())
                .collect::<Vec<_>>()
                .join(&Tok::P(','))
        } else {
            src.get(k).map(|a| trim(a).to_vec()).unwrap_or_default()
        }
    };
    let mut out: Vec<Tok> = Vec::new();
    let mut i = 0;
    let b = &m.body;
    while i < b.len() {
        let near_paste = |i: usize| {
            let next = b[i + 1..].iter().find(|t| !matches!(t, Tok::Ws(_)));
            let prev = b[..i].iter().rev().find(|t| !matches!(t, Tok::Ws(_)));
            next == Some(&Tok::P('#')) || prev == Some(&Tok::P('#'))
        };
        match &b[i] {
            Tok::P('#') if b.get(i + 1) == Some(&Tok::P('#')) => {
                out.push(Tok::P('#'));
                out.push(Tok::P('#'));
                i += 2;
                continue;
            }
            Tok::P('#') => {
                let j = i + 1 + usize::from(matches!(b.get(i + 1), Some(Tok::Ws(_))));
                if let Some(k) = b.get(j).and_then(|t| match t {
                    Tok::Id(n) => index(n),
                    _ => None,
                }) {
                    let s: String = get(raw, k).iter().map(|t| t.text().into_owned()).collect();
                    out.push(Tok::Str(format!(
                        "\"{}\"",
                        s.replace('\\', "\\\\").replace('"', "\\\"")
                    )));
                    i = j + 1;
                    continue;
                }
                out.push(Tok::P('#'));
            }
            Tok::Id(n) => match index(n) {
                Some(k) => out.extend(get(if near_paste(i) { raw } else { full }, k)),
                None => out.push(b[i].clone()),
            },
            t => out.push(t.clone()),
        }
        i += 1;
    }
    paste(out)
}

struct Eval<'a> {
    t: &'a [Tok],
    i: usize,
    macros: &'a HashMap<String, Macro>,
}

impl Eval<'_> {
    fn p(&mut self, s: &str) -> bool {
        let m = s
            .chars()
            .enumerate()
            .all(|(k, c)| self.t.get(self.i + k) == Some(&Tok::P(c)));
        if m {
            self.i += s.len();
        }
        m
    }

    fn ternary(&mut self) -> i64 {
        let c = self.binary(0);
        if self.p("?") {
            let a = self.ternary();
            self.p(":");
            let b = self.ternary();
            return if c != 0 { a } else { b };
        }
        c
    }

    fn binary(&mut self, level: usize) -> i64 {
        const OPS: [&[&str]; 10] = [
            &["||"],
            &["&&"],
            &["|"],
            &["^"],
            &["&"],
            &["==", "!="],
            &["<=", ">=", "<", ">"],
            &["<<", ">>"],
            &["+", "-"],
            &["*", "/", "%"],
        ];
        if level == OPS.len() {
            return self.unary();
        }
        let mut a = self.binary(level + 1);
        'outer: loop {
            for op in OPS[level] {
                // Do not read `|` out of `||`, `&` out of `&&` or `<` out of `<<`.
                if op.len() == 1 && "|&<>".contains(op) {
                    let c = op.chars().next().expect("one char");
                    if self.t.get(self.i + 1) == Some(&Tok::P(c)) {
                        continue;
                    }
                }
                if self.p(op) {
                    let b = self.binary(level + 1);
                    a = match *op {
                        "||" => i64::from(a != 0 || b != 0),
                        "&&" => i64::from(a != 0 && b != 0),
                        "|" => a | b,
                        "^" => a ^ b,
                        "&" => a & b,
                        "==" => i64::from(a == b),
                        "!=" => i64::from(a != b),
                        "<=" => i64::from(a <= b),
                        ">=" => i64::from(a >= b),
                        "<" => i64::from(a < b),
                        ">" => i64::from(a > b),
                        "<<" => a.wrapping_shl(b as u32),
                        ">>" => a.wrapping_shr(b as u32),
                        "+" => a.wrapping_add(b),
                        "-" => a.wrapping_sub(b),
                        "*" => a.wrapping_mul(b),
                        "/" => a.checked_div(b).unwrap_or(0),
                        _ => a.checked_rem(b).unwrap_or(0),
                    };
                    continue 'outer;
                }
            }
            return a;
        }
    }

    fn unary(&mut self) -> i64 {
        if self.p("!") {
            return i64::from(self.unary() == 0);
        }
        if self.p("-") {
            return self.unary().wrapping_neg();
        }
        if self.p("+") {
            return self.unary();
        }
        if self.p("~") {
            return !self.unary();
        }
        if self.p("(") {
            let v = self.ternary();
            self.p(")");
            return v;
        }
        let Some(t) = self.t.get(self.i) else {
            return 0;
        };
        self.i += 1;
        match t {
            Tok::Num(n) => number(n),
            Tok::Str(s) => s.chars().nth(1).map_or(0, |c| i64::from(c as u32)),
            Tok::Id(n) if n == "defined" => {
                let paren = self.p("(");
                let v = match self.t.get(self.i) {
                    Some(Tok::Id(n)) => self.macros.contains_key(n),
                    _ => false,
                };
                self.i += 1;
                if paren {
                    self.p(")");
                }
                i64::from(v)
            }
            Tok::Id(_) => {
                // An unknown function-like macro such as __has_include(...) is 0.
                if self.t.get(self.i) == Some(&Tok::P('(')) {
                    let mut depth = 0;
                    while let Some(t) = self.t.get(self.i) {
                        self.i += 1;
                        match t {
                            Tok::P('(') => depth += 1,
                            Tok::P(')') => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                0
            }
            _ => 0,
        }
    }
}

fn number(s: &str) -> i64 {
    let t = s
        .trim_end_matches(['u', 'U', 'l', 'L'])
        .to_ascii_lowercase();
    if let Some(h) = t.strip_prefix("0x") {
        i64::from_str_radix(h, 16).unwrap_or(0)
    } else if t.len() > 1 && t.starts_with('0') {
        i64::from_str_radix(&t[1..], 8).unwrap_or(0)
    } else {
        t.parse().unwrap_or(0)
    }
}

/// Preprocess `text`, the cleaned contents of `path`.
pub fn run(cfg: &Config, src: &Sources, path: &str, text: &str) -> Output {
    let mut pp = Pp {
        cfg,
        src,
        macros: HashMap::new(),
        once: BTreeSet::new(),
        stack: Vec::new(),
        opened: 0,
        out: Output::default(),
    };
    for p in &cfg.predefined {
        // `NAME`, `NAME=value`, `NAME(args)=value`; `:=` also blocks redefinition,
        // which doxinc applies to every predefined macro, as Doxygen does.
        let (head, body) = match p.split_once('=') {
            Some((h, b)) => (h.trim_end_matches(':'), b),
            None => (p.as_str(), "1"),
        };
        if let Some((n, mut m)) = parse_define(&format!("{head} {body}")) {
            m.predefined = true;
            pp.macros.insert(n, m);
        }
    }

    let mut cur = Cursor {
        s: text,
        pos: 0,
        line: 1,
        unclosed: None,
    };
    let mut conds: Vec<Cond> = Vec::new();
    // Text is expanded in runs so a macro call may span lines.
    let mut pending: Vec<&str> = Vec::new();
    let flush = |pp: &mut Pp, pending: &mut Vec<&str>| {
        if pending.is_empty() {
            return;
        }
        let joined = pending.concat();
        pending.clear();
        if !cfg.macro_expansion {
            pp.out.text.push_str(&joined);
            return;
        }
        let toks = pp.expand(&lex(&joined), false, &mut Vec::new());
        for t in &toks {
            pp.out.text.push_str(&t.text());
        }
    };
    // Name tested by the directive just before, to recognise include guards.
    let mut guard = String::new();
    let mut first = true;
    while let Some((line, piece)) = cur.next() {
        let active = conds.last().is_none_or(|c| c.active);
        match piece {
            Piece::Text(t) if active => pending.push(t),
            Piece::Text(t) => {
                flush(&mut pp, &mut pending);
                blank(&mut pp.out.text, t);
            }
            Piece::Directive(raw) => {
                flush(&mut pp, &mut pending);
                let (name, rest) = split_directive(raw);
                let start = pp.out.text.len();
                let inc = pp.directive(&name, &rest, line, path, &mut conds, 0);
                pp.out.includes.extend(inc);
                // Doxygen does not document `#ifndef G` / `#define G`.
                let is_guard = name == "define" && !guard.is_empty() && rest.trim() == guard;
                // Only the first directives of a file can be its guard.
                let opening = std::mem::take(&mut first);
                guard = match name.as_str() {
                    _ if !opening => String::new(),
                    "ifndef" => rest.trim().to_string(),
                    "if" => rest
                        .trim()
                        .strip_prefix("!defined")
                        .map(|r| r.trim().trim_matches(['(', ')', ' ']).to_string())
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                if active && name == "define" && !is_guard {
                    own_define(&mut pp.out, raw, line, start);
                } else {
                    blank(&mut pp.out.text, raw);
                }
            }
        }
    }
    flush(&mut pp, &mut pending);
    for c in conds {
        pp.out
            .errors
            .push((c.line, "conditional is never closed with `#endif`".into()));
    }
    if let Some(l) = cur.unclosed {
        pp.out.errors.push((l, "comment is never closed".into()));
    }
    pp.out
}

fn blank(out: &mut String, raw: &str) {
    out.extend(raw.chars().filter(|&c| c == '\n'));
}

/// Record a `#define` of the file itself. A trailing comment stays in the text,
/// so `/**<` after a macro attaches to it like after any declaration.
fn own_define(out: &mut Output, raw: &str, line: usize, start: usize) {
    let hash = raw.find('#').unwrap_or(0);
    let kw = raw[hash..].find("define").unwrap_or(0) + hash + "define".len();
    let ws = raw[kw..].len() - raw[kw..].trim_start_matches([' ', '\t', '\\', '\n']).len();
    let at = kw + ws;
    let name: String = raw[at..].chars().take_while(|&c| is_id(c)).collect();
    let mut rest = &raw[at + name.len()..];
    let mut params = None;
    if let Some(r) = rest.strip_prefix('(')
        && let Some(close) = r.find(')')
    {
        params = Some(
            strip_comments(&r[..close].replace("\\\n", " "))
                .split(',')
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect(),
        );
        rest = &r[close + 1..];
    }
    // Split off a trailing comment; comments inside the body are dropped.
    let toks = lex(rest);
    let mut body = String::new();
    let mut tail = String::new();
    let last_code = toks
        .iter()
        .rposition(|t| !matches!(t, Tok::Ws(_) | Tok::Comment(_)));
    for (i, t) in toks.iter().enumerate() {
        match t {
            Tok::Comment(c) if last_code.is_none_or(|l| i > l) => tail.push_str(c),
            Tok::Comment(c) => {
                body.push(' ');
                body.extend(c.chars().filter(|&c| c == '\n'));
            }
            t => body.push_str(&t.text()),
        }
    }
    let before_name = &raw[..at];
    let name_line = line + before_name.matches('\n').count();
    let col = raw[before_name.rfind('\n').map_or(0, |p| p + 1)..at]
        .chars()
        .count()
        + 1;
    let end_line = line
        + body
            .strip_suffix('\n')
            .unwrap_or(&body)
            .matches('\n')
            .count();
    out.text.push(' ');
    let end = out.text.len();
    out.text.push_str(&tail);
    // Keep the line count of the source.
    let used = tail.matches('\n').count();
    for _ in used..raw.matches('\n').count() {
        out.text.push('\n');
    }
    out.defines.push(Define {
        name,
        params,
        body: body.trim_start_matches([' ', '\t', '\\', '\n']).to_string(),
        line: name_line,
        col,
        end_line,
        start,
        end,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(extra: &str) -> Config {
        Config::parse(
            &format!("INPUT = .\nGENERATE_XML = YES\nGENERATE_HTML = NO\nGENERATE_LATEX = NO\nXML_PROGRAMLISTING = NO\nMACRO_EXPANSION = YES\n{extra}"),
            "Doxyfile",
            Path::new("."),
        )
        .unwrap()
    }

    fn pp(extra: &str, text: &str) -> Output {
        run(&cfg(extra), &Sources::default(), "mem.h", text)
    }

    #[test]
    fn keeps_line_count() {
        let src =
            "#define F(a) a\n/** c\n */\nint x;\nF(int\n y)\n;\n#if 0\nint z;\n#endif\nint w;\n";
        let o = pp("", src);
        assert_eq!(o.text.matches('\n').count(), src.matches('\n').count());
        let line = |s: &str| o.text[..o.text.find(s).unwrap()].matches('\n').count() + 1;
        assert_eq!(line("int w"), 11);
        assert!(!o.text.contains("int z"));
    }

    #[test]
    fn conditionals_and_arithmetic() {
        let src = "#if defined(A) && A >= 2 || !defined B && (1 << 2) == 4\nint yes;\n#elif 1\nint no;\n#else\nint no2;\n#endif\n";
        assert!(pp("PREDEFINED = A=2\n", src).text.contains("int yes"));
        assert!(!pp("PREDEFINED = A=2\n", src).text.contains("int no"));
        assert!(pp("PREDEFINED = A=1 B\n", src).text.contains("int no;"));
    }

    #[test]
    fn predefined_wins_and_only_predef_expands() {
        let src = "#define API(x) __declspec(dllexport) x\n#define N 3\nAPI(int) f(int a[N]);\n";
        let o = pp("PREDEFINED = \"API(x)=x\"\nEXPAND_ONLY_PREDEF = YES\n", src);
        assert!(o.text.contains("int f(int a[N]);"), "{}", o.text);
        let o = pp("PREDEFINED = \"API(x)=x\"\n", src);
        assert!(o.text.contains("int f(int a[3]);"), "{}", o.text);
    }

    #[test]
    fn stringify_paste_varargs() {
        let src = "#define S(x) #x\n#define P(a,b) a##b\n#define V(f, ...) f(__VA_ARGS__)\nS(a b) P(foo, bar) V(g, 1, 2);\n";
        let o = pp("", src);
        assert!(o.text.contains("\"a b\" foobar g(1,2);"), "{}", o.text);
    }

    #[test]
    fn define_record_and_trailing_comment() {
        let o = pp(
            "",
            "#define A 1 /**< doc */\n#define M(a, b) a \\\n  b\nint z;\n",
        );
        assert_eq!(o.defines[0].body.trim(), "1");
        assert!(o.text.contains("/**< doc */"));
        assert_eq!(o.defines[1].end_line, 3);
        assert_eq!(o.defines[1].params.as_ref().unwrap().len(), 2);
    }

    #[test]
    fn unbalanced_conditional_is_reported() {
        assert_eq!(pp("", "#if 1\nint a;\n").errors.len(), 1);
        assert_eq!(pp("", "#endif\n").errors.len(), 1);
    }

    #[test]
    fn skeleton_ignores_comments_and_text() {
        let a = Skeleton::new("#define A 1 /* x */\nint a;\n");
        let b = Skeleton::new("/** new doc */\n#define A   1\nint b, c;\n");
        let c = Skeleton::new("#define A 2\nint a;\n");
        assert_eq!(a.hash, b.hash);
        assert_ne!(a.hash, c.hash);
    }
}
