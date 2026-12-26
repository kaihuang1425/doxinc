//! Documentation comments: finding them, splitting structural commands, and
//! dividing text into brief and detailed parts.

use crate::doc;
use crate::model::*;

#[derive(Debug, Clone)]
pub struct Comment {
    pub start: usize,
    pub end: usize,
    pub doc: bool,
    /// `/**<` and `///<` document what precedes them.
    pub trailing: bool,
    pub raw: String,
}

/// Every comment in `text`; runs of `///` lines are merged into one.
pub fn find(text: &str) -> Vec<Comment> {
    let b = text.as_bytes();
    let mut out: Vec<Comment> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                let q = b[i];
                i += 1;
                while i < b.len() && b[i] != q && b[i] != b'\n' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i += 1;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let start = i;
                i = text[i + 2..].find("*/").map_or(b.len(), |p| i + 2 + p + 2);
                let raw = &text[start..i];
                // `/***` banners and `/**/` are not documentation.
                let doc = (raw.starts_with("/**") && !raw.starts_with("/***") && raw.len() > 4)
                    || raw.starts_with("/*!");
                out.push(Comment {
                    start,
                    end: i,
                    doc,
                    trailing: doc && raw[3..].starts_with('<'),
                    raw: raw.to_string(),
                });
            }
            b'/' if b.get(i + 1) == Some(&b'/') => {
                let start = i;
                i = text[i..].find('\n').map_or(b.len(), |p| i + p);
                let raw = &text[start..i];
                let doc =
                    (raw.starts_with("///") && !raw.starts_with("////")) || raw.starts_with("//!");
                let trailing = doc && raw[3..].starts_with('<');
                if let Some(prev) = out.last_mut()
                    && doc
                    && prev.doc
                    && prev.raw.starts_with("//")
                    && column(text, start) == column(text, prev.end - last_line(&prev.raw).len())
                    && text[prev.end..start].trim().is_empty()
                    && text[prev.end..start].matches('\n').count() == 1
                {
                    prev.raw.push('\n');
                    prev.raw.push_str(raw);
                    prev.end = i;
                    continue;
                }
                out.push(Comment {
                    start,
                    end: i,
                    doc,
                    trailing,
                    raw: raw.to_string(),
                });
            }
            _ => i += 1,
        }
    }
    out
}

fn last_line(s: &str) -> &str {
    s.rsplit('\n').next().unwrap_or(s)
}

/// Column at `at`. Runs of `///` lines are one comment only when aligned.
fn column(text: &str, at: usize) -> usize {
    let line = text[..at].rfind('\n').map_or(0, |p| p + 1);
    expand_tabs(&text[line..at]).chars().count()
}

fn expand_tabs(s: &str) -> String {
    expand_tabs_from(s, 0)
}

fn expand_tabs_from(s: &str, mut col: usize) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c == '\t' {
            let n = 4 - col % 4;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

/// How the text of a comment divides into brief and details when it has no
/// `@brief`, which depends on how the comment is written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Split {
    /// Javadoc style with JAVADOC_AUTOBRIEF: the first sentence is the brief.
    Sentence,
    /// A single `///` or `//!` line: all of it is the brief.
    Whole,
    /// Qt style, or Javadoc without JAVADOC_AUTOBRIEF: all details.
    Details,
}

impl Comment {
    pub fn split(&self, javadoc_autobrief: bool) -> Split {
        let line = self.raw.starts_with("//");
        if line && !self.raw.contains('\n') {
            Split::Whole
        } else if javadoc_autobrief && self.raw.as_bytes()[2] != b'!' {
            Split::Sentence
        } else {
            Split::Details
        }
    }

    /// Comment text without markers, one line per source line.
    pub fn body(&self) -> String {
        let raw = self.raw.as_str();
        let mut lines: Vec<String> = Vec::new();
        if raw.starts_with("//") {
            for l in raw.lines() {
                let l = expand_tabs(l.trim_start());
                let l = l.get(3..).unwrap_or("");
                lines.push(l.strip_prefix('<').unwrap_or(l).to_string());
            }
        } else {
            let inner = raw[3..].strip_suffix("*/").unwrap_or(&raw[3..]);
            let inner = inner.strip_prefix('<').unwrap_or(inner);
            let inner = inner.trim_end_matches('*');
            for (i, source) in inner.lines().enumerate() {
                let l = expand_tabs(source);
                if i == 0 {
                    lines.push(l);
                    continue;
                }
                let t = l.trim_start();
                let stars = t.len() - t.trim_start_matches('*').len();
                // `**bold**` at the start of a line is text; ` * ` is a marker.
                let marker = if stars > 0
                    && (stars == 1 || t[stars..].starts_with(' ') || t.len() == stars)
                {
                    stars
                } else {
                    0
                };
                if marker > 0 {
                    // Doxygen counts one column too many after the star, which
                    // shows where tabs follow it.
                    let col = l.chars().count() - t.chars().count() + marker + 1;
                    let rest = &source.trim_start()[marker..];
                    lines.push(expand_tabs_from(rest, col));
                } else {
                    lines.push(l);
                }
            }
        }
        lines.join("\n")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// The declaration after (or, for `<` comments, before) the comment.
    Next,
    File(String),
    Group {
        name: String,
        title: Option<String>,
        defines: bool,
    },
    MemberGroup(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    /// `docs` is `text` parsed; `detail` starts at byte `split` of it.
    Docs {
        target: Target,
        docs: Docs,
        text: String,
        split: usize,
    },
    Open,
    Close,
    Cond,
    EndCond,
}

#[derive(Debug, Default)]
pub struct Parsed {
    pub entries: Vec<Entry>,
    pub errors: Vec<(usize, String)>,
    pub warnings: Vec<(usize, String)>,
}

/// Commands that move documentation to another symbol or page. doxinc refuses
/// them, because ignoring one would silently lose text.
const UNSUPPORTED: &[&str] = &[
    "fn",
    "var",
    "typedef",
    "def",
    "struct",
    "union",
    "enum",
    "class",
    "namespace",
    "property",
    "page",
    "mainpage",
    "subpage",
    "section",
    "subsection",
    "subsubsection",
    "paragraph",
    "dir",
    "example",
    "copydoc",
    "copybrief",
    "copydetails",
    "include",
    "includelineno",
    "includedoc",
    "snippet",
    "snippetdoc",
    "dontinclude",
    "line",
    "skip",
    "skipline",
    "until",
    "image",
    "dot",
    "dotfile",
    "msc",
    "mscfile",
    "startuml",
    "htmlonly",
    "latexonly",
    "xmlonly",
    "manonly",
    "rtfonly",
    "docbookonly",
    "htmlinclude",
    "if",
    "ifnot",
    "else",
    "elseif",
    "endif",
    "xrefitem",
    "cite",
    "overload",
    "relates",
    "related",
    "memberof",
    "extends",
    "implements",
    "interface",
    "category",
    "protocol",
    "package",
    "idlexcept",
    "headerfile",
    "weakgroup",
    "tableofcontents",
    "showinitializer",
    "hideinitializer",
    "callgraph",
    "callergraph",
    "nosubgrouping",
    "f",
    "qualifier",
    "secreflist",
    "secrefitem",
    "vhdlflow",
    "raisewarning",
    "showdate",
    "doxyconfig",
    "concept",
    "module",
    "requirement",
    "satisfies",
    "verifies",
    "plantumlfile",
];

struct Cmd {
    /// Byte offset of the `\` or `@`.
    at: usize,
    /// Offset just after the command name.
    end: usize,
    name: String,
}

/// Commands in `s` outside code and verbatim blocks and code spans.
fn commands(s: &str) -> Vec<Cmd> {
    let mut out = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'`' => {
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                let ticks = &s[i..i + n];
                let line_start = s[..i].rfind('\n').map_or(0, |p| p + 1);
                let fence = n >= 3 && s[line_start..i].trim().is_empty();
                let rest = &s[i + n..];
                let close = if fence {
                    rest.find(&format!("\n{ticks}"))
                        .or_else(|| {
                            // Closing fences may be indented.
                            let mut off = 0;
                            rest.split_inclusive('\n').find_map(|l| {
                                let here = off;
                                off += l.len();
                                (here > 0 && l.trim_start().starts_with(ticks)).then_some(here)
                            })
                        })
                        .map(|p| p + rest[p..].find(ticks).unwrap_or(0))
                } else {
                    // A code span ends within its paragraph or not at all.
                    let para = rest.find("\n\n").unwrap_or(rest.len());
                    rest[..para].find(ticks)
                };
                i += n + close.map_or(0, |p| p + n);
            }
            b'"' => {
                // A quoted text on one line holds no commands: `"@{"`.
                let rest = &s[i + 1..];
                let n = rest.find(['"', '\n']).unwrap_or(rest.len());
                i += if rest[n..].starts_with('"') { n + 2 } else { 1 };
            }
            b'\\' | b'@' => {
                let prev = s[..i].chars().next_back();
                let rest = &s[i + 1..];
                let next = rest.chars().next();
                if matches!(next, Some('\\' | '@')) {
                    i += 2;
                    continue;
                }
                if prev.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    i += 1;
                    continue; // mail address or path
                }
                if let Some(c @ ('{' | '}')) = next {
                    out.push(Cmd {
                        at: i,
                        end: i + 2,
                        name: c.to_string(),
                    });
                    i += 2;
                    continue;
                }
                let n = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                if n == 0 || rest.starts_with(|c: char| c.is_ascii_digit()) {
                    i += 1;
                    continue;
                }
                let name = &rest[..n];
                let end = i + 1 + n;
                out.push(Cmd {
                    at: i,
                    end,
                    name: name.to_string(),
                });
                i = match name {
                    "code" | "verbatim" => {
                        let stop = format!("end{name}");
                        s[end..].find(&stop).map_or(end, |p| end + p + stop.len())
                    }
                    _ => end,
                };
            }
            _ => i += 1,
        }
    }
    out
}

/// Commands that end a brief description.
pub fn is_section(name: &str) -> bool {
    matches!(
        name,
        "param"
            | "tparam"
            | "return"
            | "returns"
            | "result"
            | "retval"
            | "exception"
            | "throw"
            | "throws"
            | "note"
            | "warning"
            | "attention"
            | "remark"
            | "remarks"
            | "see"
            | "sa"
            | "since"
            | "version"
            | "author"
            | "authors"
            | "date"
            | "copyright"
            | "pre"
            | "post"
            | "invariant"
            | "important"
            | "par"
            | "deprecated"
            | "todo"
            | "bug"
            | "test"
            | "details"
            | "li"
            | "arg"
    )
}

/// Split at the end of the first sentence, as JAVADOC_AUTOBRIEF does.
fn sentence_end(s: &str) -> usize {
    let cmds = commands(s);
    let stop = cmds
        .iter()
        .find(|c| is_section(&c.name) || matches!(c.name.as_str(), "code" | "verbatim"))
        .map_or(s.len(), |c| c.at);
    let b = s.as_bytes();
    let mut i = 0;
    let mut seen = false;
    while i < stop {
        match b[i] {
            b'\n' => {
                let next = &s[i + 1..stop];
                let l = next.split('\n').next().unwrap_or("");
                // A blank line, or the start of a list or code block, ends it.
                if seen && (l.trim().is_empty() || starts_block(l)) {
                    return i;
                }
            }
            // Quoted text on one line is opaque.
            b'"' => {
                seen = true;
                let line = s[i + 1..stop].split('\n').next().unwrap_or("");
                i += line.find('"').map_or(0, |q| q + 1);
            }
            b'.' | b'!' | b'?' if seen && !matches!(b[i - 1], b'\\' | b'@') => {
                match stop_at(&b[i..stop]) {
                    (n, true) => return i + n,
                    (n, false) => i += n - 1,
                }
            }
            c if !c.is_ascii_whitespace() => seen = true,
            _ => {}
        }
        i += 1;
    }
    stop
}

/// Whether the punctuation at the start of `b` ends a sentence, and its length.
fn stop_at(b: &[u8]) -> (usize, bool) {
    let next = |k: usize| b.get(k).copied().unwrap_or(b' ');
    let word = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b')');
    if b[0] != b'.' {
        return (1, !(word(next(1)) || matches!(next(1), b'(' | b'=' | b'<')));
    }
    let dots = b.iter().take_while(|&&c| c == b'.').count();
    let after = next(dots);
    match dots {
        _ if word(after) => (dots, false),
        1 if matches!(after, b',' | b':' | b';' | b'\\') => (1, false),
        1 if matches!(after, b'!' | b'?') => (2, true),
        2 => (2, after.is_ascii_whitespace()),
        3.. => (3, false), // an ellipsis
        _ => (1, true),
    }
}

fn starts_block(l: &str) -> bool {
    let t = l.trim_start();
    doc::list_marker(t).is_some() || t.starts_with("```") || t.starts_with("~~~")
}

fn split_brief(s: &str, split: Split) -> (String, String, usize) {
    // A comment that opens with a heading has no brief.
    let split = if doc::heading(s.trim_start()).is_some() {
        Split::Details
    } else {
        split
    };
    let cmds = commands(s);
    if let Some(k) = cmds
        .iter()
        .position(|c| matches!(c.name.as_str(), "brief" | "short"))
    {
        let c = &cmds[k];
        let before = &s[..c.at];
        let rest = &s[c.end..];
        let mut end = cmds[k + 1..]
            .iter()
            .find(|c| {
                is_section(&c.name)
                    || matches!(c.name.as_str(), "code" | "verbatim" | "brief" | "short")
            })
            .map_or(rest.len(), |n| n.at - c.end);
        let lead = rest.len() - rest.trim_start_matches([' ', '\n']).len();
        let mut off = lead.min(end);
        for l in rest[off..end].split_inclusive('\n') {
            if l.trim().is_empty() && off > lead {
                end = off;
                break;
            }
            off += l.len();
        }
        if split == Split::Sentence {
            end = lead.min(end) + sentence_end(&rest[lead.min(end)..end]);
        }
        let brief = rest[..end].to_string();
        // Text before `@brief` belongs to the details.
        let detail = format!("{before}{}", &rest[end..]);
        let at = s[..c.end + end].matches('\n').count() - before.matches('\n').count();
        return (brief, detail, at);
    }
    if split != Split::Details {
        let e = if split == Split::Sentence {
            sentence_end(s)
        } else {
            cmds.iter()
                .find(|c| is_section(&c.name))
                .map_or(s.len(), |c| c.at)
        };
        return (
            s[..e].to_string(),
            s[e..].to_string(),
            s[..e].matches('\n').count(),
        );
    }
    (String::new(), s.to_string(), 0)
}

/// Doxygen adds a full stop to briefs that start with a capital.
pub fn punctuate(brief: &mut [Para]) {
    let first = brief.first().and_then(|p| doc::first_char(p));
    let last = brief.last().and_then(|p| doc::last_char(p));
    if first.is_some_and(char::is_uppercase)
        && last.is_some_and(|c| !matches!(c, '.' | '!' | '?' | ':') && c.is_ascii())
        && let Some(p) = brief.last_mut()
    {
        p.push(Node::Text(".".into()));
    }
}

/// Interpret one comment. `line` is its first line, for messages.
pub fn parse(text: &str, line: usize, split: Split) -> Parsed {
    let mut out = Parsed::default();
    let mut target = Target::Next;
    let mut ingroups: Vec<String> = Vec::new();
    let mut buf = String::new();
    let mut buf_line = line;
    let mut pos = 0;
    // `@{` takes effect after the documentation around it is complete.
    let mut opens = 0;
    let line_at = |p: usize| line + text[..p].matches('\n').count();

    let start = line;
    #[allow(clippy::too_many_arguments)]
    fn flush(
        out: &mut Parsed,
        target: &mut Target,
        ingroups: &mut Vec<String>,
        buf: &mut String,
        (line, start): (usize, usize),
        split: Split,
        opens: &mut usize,
    ) {
        let t = std::mem::replace(target, Target::Next);
        let text = std::mem::take(buf);
        let groups = std::mem::take(ingroups);
        let (brief, mut detail, skip) = split_brief(&text, split);
        let base = doc::min_indent(&text);
        if !brief.is_empty() && !detail.starts_with('\n') {
            // The rest of a line is not indented text.
            detail = format!("{}{}", " ".repeat(base), detail.trim_start_matches(' '));
        }
        let mut b = doc::parse(&brief, line, start, base);
        let lead = brief.lines().next_back().map_or(base, doc::indent_of);
        let mut d = doc::parse_after(&detail, line + skip, start, base, lead);
        for r in [&mut b, &mut d] {
            out.errors.append(&mut r.errors);
            out.warnings.append(&mut r.warnings);
        }
        let docs = Docs {
            brief: b.paras,
            detail: d.paras,
            ingroups: groups,
        };
        if t != Target::Next || !docs.is_empty() || !docs.ingroups.is_empty() {
            let split = brief.len();
            out.entries.push(Entry::Docs {
                target: t,
                docs,
                text: brief + &detail,
                split,
            });
        }
        out.entries
            .extend(std::iter::repeat_n(Entry::Open, std::mem::take(opens)));
    }

    let cmds = commands(text);
    let mut k = 0;
    while k < cmds.len() {
        let c = &cmds[k];
        k += 1;
        if c.at < pos {
            continue;
        }
        let eol = text[c.end..].find('\n').map_or(text.len(), |p| c.end + p);
        let arg = text[c.end..eol].trim();
        let structural = |t: &Target| !matches!(t, Target::Next);
        match c.name.as_str() {
            "file" | "defgroup" | "addtogroup" | "name" => {
                buf.push_str(&text[pos..c.at]);
                if structural(&target) || (c.name == "name" && !buf.trim().is_empty()) {
                    flush(
                        &mut out,
                        &mut target,
                        &mut ingroups,
                        &mut buf,
                        (buf_line, start),
                        split,
                        &mut opens,
                    );
                    buf_line = line_at(c.at);
                }
                // A command may be followed by another on the same line.
                let stop = cmds
                    .get(k)
                    .map_or(eol, |n| if c.name == "file" { eol.min(n.at) } else { eol });
                let arg = text[c.end..stop].trim();
                let (first, rest) = arg.split_once(char::is_whitespace).unwrap_or((arg, ""));
                target = match c.name.as_str() {
                    "file" => Target::File(arg.trim_matches('"').to_string()),
                    "name" => Target::MemberGroup(arg.to_string()),
                    cmd => {
                        if first.is_empty() {
                            out.errors
                                .push((line_at(c.at), format!("`@{cmd}` needs a group name")));
                        }
                        let t = rest.trim().trim_matches('"');
                        Target::Group {
                            name: first.to_string(),
                            title: (!t.is_empty()).then(|| t.to_string()),
                            defines: cmd == "defgroup",
                        }
                    }
                };
                pos = stop;
            }
            "ingroup" => {
                buf.push_str(&text[pos..c.at]);
                ingroups.extend(arg.split_whitespace().map(str::to_string));
                pos = eol;
            }
            "{" => {
                buf.push_str(&text[pos..c.at]);
                pos = c.end;
                opens += 1;
            }
            "}" | "cond" | "endcond" => {
                buf.push_str(&text[pos..c.at]);
                flush(
                    &mut out,
                    &mut target,
                    &mut ingroups,
                    &mut buf,
                    (buf_line, start),
                    split,
                    &mut opens,
                );
                out.entries.push(match c.name.as_str() {
                    "}" => Entry::Close,
                    "cond" => Entry::Cond,
                    _ => Entry::EndCond,
                });
                buf_line = line_at(c.at);
                pos = if c.name == "cond" { eol } else { c.end };
            }
            "internal" => {
                buf.push_str(&text[pos..c.at]);
                let end = cmds[k..].iter().find(|n| n.name == "endinternal");
                pos = end.map_or(text.len(), |n| n.end);
            }
            n if UNSUPPORTED.contains(&n) => {
                out.errors.push((
                    line_at(c.at),
                    format!("documentation command `@{n}` is not supported"),
                ));
            }
            _ => {}
        }
    }
    buf.push_str(&text[pos.min(text.len())..]);
    flush(
        &mut out,
        &mut target,
        &mut ingroups,
        &mut buf,
        (buf_line, start),
        split,
        &mut opens,
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_doc_comments_not_strings_or_banners() {
        let c = find(
            "char *s = \"/** no */\"; /** yes */ /*** no */ /**< t */ /**/ // x\n/// a\n/// b\n",
        );
        let docs: Vec<_> = c.iter().filter(|c| c.doc).collect();
        assert_eq!(docs.len(), 3);
        assert!(docs[1].trailing);
        assert_eq!(docs[2].body(), " a\n b");
    }

    #[test]
    fn tabs_after_a_star_end_one_column_early() {
        let c = find("/**\n *\t\tx\n */ /**\n\t\tx\n*/");
        let line = |k: usize| c[k].body().lines().nth(1).unwrap().to_string();
        assert_eq!((line(0), line(1)), ("     x".into(), "        x".into()));
    }

    #[test]
    fn brief_stops_at_sentence_blank_or_section() {
        assert_eq!(split_brief("One. Two.", Split::Sentence).0, "One.");
        assert_eq!(
            split_brief("Uses e.g.x one\n\nTwo", Split::Sentence).0,
            "Uses e.g.x one"
        );
        assert_eq!(split_brief("Sum\n@return x", Split::Sentence).0, "Sum");
        assert_eq!(
            split_brief("d\n@brief B b.\n\nmore", Split::Sentence).0,
            " B b."
        );
        assert_eq!(
            split_brief("@brief A b. C d.\n\nmore", Split::Details).0,
            " A b. C d.\n"
        );
        assert_eq!(split_brief("Is it? Yes.", Split::Sentence).0, "Is it?");
    }

    #[test]
    fn file_and_group_in_one_block() {
        let p = parse(
            "\n@file a.h\n@brief File brief\n@defgroup g A title\n@ingroup top\n\nGroup text.\n@{\n",
            1,
            Split::Sentence,
        );
        assert_eq!(p.entries.len(), 3, "{:?}", p.entries);
        assert!(matches!(&p.entries[0], Entry::Docs { target: Target::File(f), .. } if f == "a.h"));
        assert!(
            matches!(&p.entries[1], Entry::Docs { target: Target::Group { title: Some(t), .. }, docs, .. } if t == "A title" && docs.ingroups == ["top"])
        );
        assert_eq!(p.entries[2], Entry::Open);
    }

    #[test]
    fn refuses_relocating_commands() {
        let p = parse("@fn int f(void)\ntext", 7, Split::Sentence);
        assert_eq!(p.errors[0].0, 7);
        assert!(
            parse("say `@fn` here", 1, Split::Sentence)
                .errors
                .is_empty()
        );
    }
}
