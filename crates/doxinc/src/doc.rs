//! Documentation text to a tree: the subset of Markdown and Doxygen commands
//! used in C API comments. Constructs outside the subset are reported.

use crate::comment::is_section;
use crate::model::*;

#[derive(Debug, Default)]
pub struct Doc {
    pub paras: Vec<Para>,
    pub errors: Vec<(usize, String)>,
    pub warnings: Vec<(usize, String)>,
}

#[derive(Debug, Clone)]
enum Item {
    Line {
        indent: usize,
        text: String,
        line: usize,
    },
    Block(Node),
}

/// Width and ordering of a list marker at the start of `t`.
pub fn list_marker(t: &str) -> Option<(usize, bool)> {
    let b = t.as_bytes();
    if t.starts_with("-# ") {
        return Some((3, true));
    }
    if matches!(b.first(), Some(b'-' | b'*' | b'+')) && b.get(1) == Some(&b' ') {
        return Some((2, false));
    }
    let n = b.iter().take_while(|c| c.is_ascii_digit()).count();
    if (1..=9).contains(&n) && matches!(b.get(n), Some(b'.')) && b.get(n + 1) == Some(&b' ') {
        return Some((n + 2, true));
    }
    None
}

pub fn first_char(p: &[Node]) -> Option<char> {
    p.iter().find_map(|n| match n {
        Node::Text(t) | Node::Word { text: t, .. } => t.trim_start().chars().next(),
        Node::Styled(..) | Node::Url(..) => Some('<'),
        _ => None,
    })
}

pub fn last_char(p: &[Node]) -> Option<char> {
    p.iter().rev().find_map(|n| match n {
        Node::Text(t) | Node::Word { text: t, .. } => t.trim_end().chars().next_back(),
        Node::Styled(_, inner) => last_char(inner).map(|_| '`'),
        Node::Url(..) => Some('/'),
        Node::Ref { .. } => Some('x'),
        _ => None,
    })
}

struct P {
    errors: Vec<(usize, String)>,
    warnings: Vec<(usize, String)>,
    /// First line of the comment and its indentation: text indented further
    /// is code, but never in the first three lines.
    start: usize,
    base: usize,
    /// Indentation of the line before the text.
    lead: usize,
}

/// Level and title of a line such as `## Title ##`.
pub fn heading(s: &str) -> Option<(usize, &str)> {
    let l = s.split('\n').next().unwrap_or("");
    let level = l.chars().take_while(|c| *c == '#').count();
    let title = l[level..]
        .trim_matches(' ')
        .trim_end_matches('#')
        .trim_end();
    ((1..=6).contains(&level) && l[level..].starts_with(' ') && !title.is_empty())
        .then_some((level, title))
}

/// A heading at the first item: level, title and number of lines. The title may
/// also be underlined with `===` or `---`.
fn heading_at(items: &[Item]) -> Option<(usize, String, usize)> {
    let Some(Item::Line { text, .. }) = items.first() else {
        return None;
    };
    if let Some((l, t)) = heading(text) {
        return Some((l, t.to_string(), 1));
    }
    let Some(Item::Line { text: under, .. }) = items.get(1) else {
        return None;
    };
    let level = match under.trim_end() {
        u if u.len() > 1 && u.trim_matches('=').is_empty() => 1,
        u if u.len() > 1 && u.trim_matches('-').is_empty() => 2,
        _ => return None,
    };
    let plain = !text.is_empty()
        && !text.starts_with(['|', '>'])
        && list_marker(text).is_none()
        && !command(text).is_some_and(is_section)
        && text.chars().any(char::is_alphanumeric);
    plain.then(|| (level, text.trim_end().to_string(), 2))
}

/// Smallest indentation of a non-blank line.
pub fn min_indent(text: &str) -> usize {
    text.split('\n')
        .filter(|l| !l.trim().is_empty())
        .map(indent_of)
        .min()
        .unwrap_or(0)
}

/// Parse `text`, which starts at `line`. It is part of a comment that starts at
/// line `start` and is indented by `base`.
pub fn parse(text: &str, line: usize, start: usize, base: usize) -> Doc {
    parse_after(text, line, start, base, base)
}

/// Like `parse`, for text that follows a line indented by `lead`.
pub fn parse_after(text: &str, line: usize, start: usize, base: usize, lead: usize) -> Doc {
    if text.trim().is_empty() {
        return Doc::default();
    }
    let mut p = P {
        errors: Vec::new(),
        warnings: Vec::new(),
        start,
        base,
        lead: lead.max(base),
    };
    let items = p.items(text, line);
    let paras = p.blocks(&items, false, true);
    Doc {
        paras,
        errors: p.errors,
        warnings: p.warnings,
    }
}

pub fn indent_of(s: &str) -> usize {
    s.len() - s.trim_start_matches(' ').len()
}

fn dedent(lines: &[&str]) -> String {
    let min = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| indent_of(l))
        .min()
        .unwrap_or(0);
    let mut v: Vec<&str> = lines.iter().map(|l| l.get(min..).unwrap_or("")).collect();
    while v.last().is_some_and(|l| l.trim().is_empty()) {
        v.pop();
    }
    while v.first().is_some_and(|l| l.trim().is_empty()) {
        v.remove(0);
    }
    v.join("\n")
}

/// A command name at `s`, if `s` starts with `@name` or `\name`.
fn command(s: &str) -> Option<&str> {
    let r = s.strip_prefix(['@', '\\'])?;
    let n = r
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(r.len());
    (n > 0 && !r.starts_with(|c: char| c.is_ascii_digit())).then(|| &r[..n])
}

/// Offset of the first section command or block start inside a text line.
fn section_at(s: &str) -> Option<usize> {
    let mut i = 0;
    let b = s.as_bytes();
    while i < b.len() {
        match b[i] {
            b'`' => {
                let n = b[i..].iter().take_while(|&&c| c == b'`').count();
                let t = &s[i..i + n];
                i += n + s[i + n..].find(t).map_or(0, |p| p + n);
            }
            b'@' | b'\\' => {
                if matches!(b.get(i + 1), Some(b'@' | b'\\')) {
                    i += 2;
                    continue;
                }
                let word_before = i > 0 && (b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_');
                if !word_before && command(&s[i..]).is_some_and(is_section) {
                    return Some(i);
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

impl P {
    /// Cut the text into lines, with code and verbatim blocks as single items
    /// and every section command at the start of its own line.
    fn items(&mut self, text: &str, first: usize) -> Vec<Item> {
        let lines: Vec<&str> = text.split('\n').collect();
        let mut out = Vec::new();
        let mut i = 0;
        let mut carry: Option<String> = None;
        while i < lines.len() {
            let owned = carry.take();
            let l: &str = owned.as_deref().unwrap_or(lines[i]);
            let no = first + i;
            let t = l.trim_start();
            let fence = ["```", "~~~"]
                .iter()
                .find(|f| t.starts_with(**f))
                .map(|f| t.chars().take_while(|c| f.starts_with(*c)).count());
            if let Some(n) = fence
                && !t[n..].contains('`')
            {
                let mark = &t[..n];
                let end = (i + 1..lines.len()).find(|&j| lines[j].trim_start().starts_with(mark));
                if let Some(e) = end {
                    let info = t[n..].trim().trim_matches(['{', '}']);
                    let word = info.split_whitespace().next().unwrap_or("");
                    let word = word.trim_start_matches('.');
                    out.push(Item::Block(Node::Code {
                        text: dedent(&lines[i + 1..e]),
                        lang: (!word.is_empty()).then(|| format!(".{word}")),
                    }));
                    i = e + 1;
                    continue;
                }
                self.errors.push((no, "code fence is never closed".into()));
            }
            // `@code` or `@verbatim` anywhere in the line.
            if let Some((at, name)) = ["code", "verbatim"].iter().find_map(|n| {
                let mut from = 0;
                while let Some(p) = l[from..].find(['@', '\\']) {
                    let at = from + p;
                    if command(&l[at..]) == Some(n) {
                        return Some((at, *n));
                    }
                    from = at + 1;
                }
                None
            }) {
                let before = &l[..at];
                if !before.trim().is_empty() {
                    push_line(&mut out, before, no);
                }
                let mut rest = &l[at + 1 + name.len()..];
                let mut lang = None;
                if name == "code"
                    && let Some((l, r)) = rest.strip_prefix('{').and_then(|r| r.split_once('}'))
                {
                    let l = l.trim().trim_start_matches('.');
                    lang = (!l.is_empty()).then(|| format!(".{l}"));
                    rest = r;
                }
                let stop = format!("end{name}");
                let mut body: Vec<String> = Vec::new();
                let mut j = i;
                let mut cur = rest.to_string();
                let tail = loop {
                    if let Some(p) = cur
                        .find(&format!("@{stop}"))
                        .or(cur.find(&format!("\\{stop}")))
                    {
                        body.push(cur[..p].to_string());
                        break Some(cur[p + 1 + stop.len()..].to_string());
                    }
                    body.push(cur);
                    j += 1;
                    match lines.get(j) {
                        Some(n) => cur = (*n).to_string(),
                        None => break None,
                    }
                };
                let Some(tail) = tail else {
                    self.errors
                        .push((no, format!("`@{name}` without `@{stop}`")));
                    return out;
                };
                let refs: Vec<&str> = body.iter().map(String::as_str).collect();
                let node = if name == "code" {
                    Node::Code {
                        text: dedent(&refs),
                        lang,
                    }
                } else {
                    Node::Verbatim(refs.join("\n"))
                };
                out.push(Item::Block(node));
                if tail.trim().is_empty() {
                    i = j + 1;
                } else {
                    carry = Some(tail);
                    i = j;
                }
                continue;
            }
            push_line(&mut out, l, no);
            i += 1;
        }
        out
    }

    fn blocks(&mut self, items: &[Item], see: bool, top: bool) -> Vec<Para> {
        let mut paras: Vec<Para> = Vec::new();
        let mut cur: Para = Vec::new();
        let mut buf = String::new();
        let mut buf_line = 0;
        let mut after_blank = top;
        // Text after a section belongs to the paragraph the section is in.
        let mut in_section = false;
        let base = items
            .iter()
            .filter_map(|i| match i {
                Item::Line { indent, text, .. } if !text.is_empty() => Some(*indent),
                _ => None,
            })
            .min()
            .unwrap_or(0);
        let base = if top { self.base } else { base };
        macro_rules! flush {
            () => {
                if !buf.trim().is_empty() {
                    let mut n = self.inline(&buf, buf_line, see);
                    cur.append(&mut n);
                }
                buf.clear();
            };
        }
        let mut i = 0;
        while i < items.len() {
            let (indent, text, line) = match &items[i] {
                Item::Block(n) => {
                    flush!();
                    cur.push(n.clone());
                    after_blank = false;
                    i += 1;
                    continue;
                }
                Item::Line { indent, text, line } => (*indent, text.as_str(), *line),
            };
            if text.is_empty() {
                flush!();
                if !cur.is_empty() && !in_section {
                    paras.push(std::mem::take(&mut cur));
                }
                in_section = false;
                after_blank = true;
                i += 1;
                continue;
            }
            if let Some(name) = command(text).filter(|n| is_section(n)) {
                flush!();
                let end = self.section(items, i, name, &mut cur, &mut paras);
                after_blank = false;
                // The text of a @deprecated, @todo, … is on another page.
                in_section = !matches!(name, "details" | "deprecated" | "todo" | "test" | "bug");
                i = end;
                continue;
            }
            if let Some((level, title, used)) = heading_at(&items[i..]) {
                if top {
                    flush!();
                    if !cur.is_empty() {
                        paras.push(std::mem::take(&mut cur));
                    }
                    let title = self.inline(&title, line, see);
                    let from = i + used;
                    let end = (from..items.len())
                        .find(|&j| heading_at(&items[j..]).is_some_and(|h| h.0 <= level))
                        .unwrap_or(items.len());
                    let body = self.blocks(&items[from..end], see, true);
                    paras.push(vec![Node::Sect {
                        level,
                        seq: 0,
                        title,
                        body,
                    }]);
                    in_section = false;
                    after_blank = true;
                    i = end;
                    continue;
                }
                self.warnings
                    .push((line, "heading inside a list or section kept as text".into()));
            }
            if text.starts_with("> ") && buf.is_empty() {
                let mut sub = Vec::new();
                let mut j = i;
                while let Some(Item::Line { text, line, .. }) = items.get(j) {
                    let Some(t) = text.strip_prefix('>') else {
                        break;
                    };
                    push_line(&mut sub, t, *line);
                    j += 1;
                }
                let body = self.blocks(&sub, see, false);
                cur.push(Node::Quote(body));
                i = j;
                continue;
            }
            // A dot alone on its line ends a list and is not printed. It also
            // takes the end of its line along, so one blank line does not count.
            if text == "." {
                i += 1;
                if matches!(items.get(i), Some(Item::Line { text, .. }) if text.is_empty()) {
                    i += 1;
                }
                if !buf.is_empty() {
                    buf.push('\n');
                }
                continue;
            }
            // Code is indented by four more than the line before the blank one.
            let before = match i.checked_sub(2).map(|k| &items[k]) {
                Some(Item::Line { indent, text, .. }) if !text.is_empty() => (*indent).max(base),
                // The first line is the rest of the line the brief ends on.
                None | Some(Item::Line { .. }) if top && i <= 2 => self.lead,
                _ => base,
            };
            if after_blank && buf.is_empty() && indent >= before + 4 && line >= self.start + 3 {
                // Indented code.
                let mut lines = Vec::new();
                let mut j = i;
                while let Some(Item::Line { indent, text, .. }) = items.get(j) {
                    if !text.is_empty() && *indent < before + 4 {
                        break;
                    }
                    lines.push(match indent.checked_sub(before + 4) {
                        Some(n) if !text.is_empty() => format!("{}{text}", " ".repeat(n)),
                        _ => String::new(),
                    });
                    j += 1;
                }
                while lines.last().is_some_and(String::is_empty) {
                    lines.pop();
                }
                if cur.is_empty() {
                    cur = paras.pop().unwrap_or_default();
                }
                cur.push(Node::Verbatim(format!("{}\n", lines.join("\n"))));
                i = j;
                // The paragraph continues only if a blank line was not consumed.
                if matches!(items.get(j - 1), Some(Item::Line { text, .. }) if text.is_empty()) {
                    paras.push(std::mem::take(&mut cur));
                    after_blank = true;
                }
                continue;
            }
            if let Some((_, ordered)) = list_marker(text) {
                flush!();
                let (node, end) = self.list(items, i, indent, ordered, see);
                cur.push(node);
                after_blank = false;
                i = end;
                continue;
            }
            if text.len() >= 3
                && ["-", "*", "_"].iter().any(|c| {
                    let t = text.replace(' ', "");
                    t.len() >= 3 && t.replace(c, "").is_empty()
                })
                && buf.is_empty()
            {
                flush!();
                cur.push(Node::Rule);
                i += 1;
                continue;
            }
            if text.starts_with('|') && text.ends_with('|') && text.len() > 1 {
                self.warnings.push((
                    line,
                    "Markdown tables are not supported; kept as text".into(),
                ));
            }
            if buf.is_empty() {
                buf_line = line;
            } else {
                // Quoted text and code keep their line breaks and indentation.
                buf.push('\n');
                buf.extend(std::iter::repeat_n(' ', indent.saturating_sub(self.base)));
            }
            buf.push_str(text);
            after_blank = false;
            i += 1;
        }
        flush!();
        if !cur.is_empty() {
            paras.push(cur);
        }
        paras
    }

    fn list(
        &mut self,
        items: &[Item],
        start: usize,
        at: usize,
        ordered: bool,
        see: bool,
    ) -> (Node, usize) {
        let mut out: Vec<Vec<Para>> = Vec::new();
        let mut i = start;
        while let Some(Item::Line { indent, text, line }) = items.get(i) {
            let Some((width, ord)) = list_marker(text) else {
                break;
            };
            if *indent != at && *indent != at + 1 && at != indent + 1 || ord != ordered {
                break;
            }
            let content = indent + width;
            let mut sub: Vec<Item> = Vec::new();
            push_line(&mut sub, &text[width..], *line);
            if let Some(Item::Line { indent, .. }) = sub.first_mut() {
                *indent += content;
            }
            i += 1;
            let mut blank = false;
            while let Some(it) = items.get(i) {
                match it {
                    Item::Line { text, .. } if text == "." => break,
                    Item::Block(..) if blank => break,
                    Item::Block(..) => {}
                    Item::Line { text, .. } if text.is_empty() => {
                        // Keep a blank line only if indented text follows it.
                        let next = items[i..].iter().find_map(|n| match n {
                            Item::Line { text, .. } if text.is_empty() => None,
                            Item::Line { indent, text, .. } => Some((*indent, text.as_str())),
                            Item::Block(..) => Some((usize::MAX, "")),
                        });
                        let Some((ni, nt)) = next else { break };
                        if ni <= *indent + 1 && list_marker(nt).is_none()
                            || nt.starts_with("> ")
                            || ni < *indent
                            || command(nt).is_some_and(is_section)
                        {
                            break;
                        }
                        blank = true;
                    }
                    Item::Line {
                        indent: li, text, ..
                    } => {
                        if command(text).is_some_and(is_section) {
                            break;
                        }
                        if list_marker(text).is_some() && *li <= *indent + 1 {
                            break;
                        }
                        if blank && *li < content.min(*indent + 2) {
                            break;
                        }
                        blank = false;
                    }
                }
                sub.push(it.clone());
                i += 1;
            }
            out.push(self.blocks(&sub, see, false));
        }
        (
            Node::List {
                ordered,
                items: out,
            },
            i,
        )
    }

    /// Parse the section starting at `items[i]`; returns the next index.
    fn section(
        &mut self,
        items: &[Item],
        i: usize,
        name: &str,
        cur: &mut Para,
        paras: &mut Vec<Para>,
    ) -> usize {
        let Item::Line { indent, text, line } = &items[i] else {
            unreachable!("sections start on a line");
        };
        let mut rest = text[1 + name.len()..].to_string();
        let line = *line;
        let mut end = i + 1;
        while let Some(it) = items.get(end) {
            match it {
                Item::Line { text, .. }
                    if text.is_empty() || command(text).is_some_and(is_section) =>
                {
                    break;
                }
                _ => end += 1,
            }
        }
        let make = |rest: &str| {
            let mut sub = Vec::new();
            push_line(&mut sub, rest, line);
            if let Some(Item::Line { indent: k, .. }) = sub.first_mut() {
                *k = *indent;
            }
            // Continuation lines are ordinary text whatever their indentation.
            let deep = items[i + 1..end]
                .iter()
                .filter_map(|x| match x {
                    Item::Line { indent, .. } => Some(*indent),
                    Item::Block(..) => None,
                })
                .min()
                .unwrap_or(0);
            sub.extend(items[i + 1..end].iter().map(|x| match x {
                Item::Line {
                    indent: k,
                    text,
                    line,
                } => Item::Line {
                    indent: indent + k - deep,
                    text: text.clone(),
                    line: *line,
                },
                b => b.clone(),
            }));
            sub
        };
        match name {
            "details" => {
                // Ends the current paragraph; what follows is ordinary text.
                if !cur.is_empty() {
                    paras.push(std::mem::take(cur));
                }
                let body = make(&rest);
                let mut b = self.blocks(&body, false, false);
                if let Some(last) = b.pop() {
                    paras.extend(b);
                    *cur = last;
                }
            }
            "param" | "tparam" | "retval" | "exception" | "throw" | "throws" => {
                let kind = match name {
                    "param" => "param",
                    "tparam" => "templateparam",
                    "retval" => "retval",
                    _ => "exception",
                };
                let mut dir = None;
                let r = rest.trim_start();
                if name == "param"
                    && let Some(x) = r.strip_prefix('[')
                    && let Some((d, tail)) = x.split_once(']')
                {
                    let d: String = d
                        .chars()
                        .filter(|c| !c.is_whitespace() && *c != ',')
                        .collect();
                    dir = match d.as_str() {
                        "in" => Some("in"),
                        "out" => Some("out"),
                        "inout" | "outin" => Some("inout"),
                        _ => {
                            self.errors
                                .push((line, format!("unknown parameter direction `[{d}]`")));
                            None
                        }
                    }
                    .map(str::to_string);
                    rest = tail.to_string();
                }
                let r = rest.trim_start();
                let n = r.find(char::is_whitespace).unwrap_or(r.len());
                let names: Vec<(String, Option<String>)> = r[..n]
                    .split(',')
                    .filter(|s| !s.is_empty())
                    .map(|s| (s.to_string(), dir.clone()))
                    .collect();
                if names.is_empty() {
                    self.warnings
                        .push((line, format!("`@{name}` without a name")));
                }
                let tail = r[n..].to_string();
                let body = make(&tail);
                let body = self.blocks(&body, false, false);
                let item = ParamDoc { names, body };
                let same =
                    |p: &Para| matches!(p.last(), Some(Node::Params { kind: k, .. }) if k == kind);
                let host = if same(cur) {
                    cur
                } else if cur.is_empty() && paras.last().is_some_and(same) {
                    // Parameters separated by blank lines still form one list.
                    paras.last_mut().expect("checked")
                } else {
                    cur.push(Node::Params {
                        kind: kind.into(),
                        items: Vec::new(),
                    });
                    cur
                };
                if let Some(Node::Params { items, .. }) = host.last_mut() {
                    items.push(item);
                }
            }
            "deprecated" | "todo" | "bug" | "test" => {
                let body = make(&rest);
                let body = self.blocks(&body, false, false);
                cur.push(Node::Xref {
                    key: name.into(),
                    seq: 0,
                    body,
                });
            }
            "li" | "arg" => {
                let body = make(&rest);
                let body = self.blocks(&body, false, false);
                if let Some(Node::List {
                    ordered: false,
                    items,
                }) = cur.last_mut()
                {
                    items.push(body);
                } else {
                    cur.push(Node::List {
                        ordered: false,
                        items: vec![body],
                    });
                }
            }
            _ => {
                let kind = match name {
                    "returns" | "result" | "return" => "return",
                    "see" | "sa" => "see",
                    "remarks" => "remark",
                    "authors" => "author",
                    n => n,
                };
                let mut title = None;
                if name == "par" {
                    let t = rest.trim().to_string();
                    title = (!t.is_empty()).then_some(t);
                    rest = String::new();
                }
                let body = make(&rest);
                let body = self.blocks(&body, kind == "see", false);
                cur.push(Node::Section {
                    kind: kind.into(),
                    title,
                    body,
                });
            }
        }
        end
    }

    fn inline(&mut self, s: &str, line: usize, see: bool) -> Vec<Node> {
        let mut out = Out::default();
        let c: Vec<char> = s.chars().collect();
        self.span(&c, 0, c.len(), line, see, &mut out);
        out.finish()
    }

    #[allow(clippy::too_many_lines)]
    fn span(&mut self, c: &[char], from: usize, to: usize, line: usize, see: bool, out: &mut Out) {
        let mut i = from;
        let at = |k: usize| if k < to { c[k] } else { '\0' };
        let ln = |i: usize| line + c[..i].iter().filter(|&&x| x == '\n').count();
        while i < to {
            let ch = c[i];
            let prev = if i > 0 { c[i - 1] } else { ' ' };
            if ch.is_whitespace() {
                while i < to && c[i].is_whitespace() {
                    i += 1;
                }
                out.text(" ");
                continue;
            }
            match ch {
                '`' => {
                    let n = c[i..to].iter().take_while(|&&x| x == '`').count();
                    let mut j = i + n;
                    let mut close = None;
                    while j < to {
                        if c[j] == '`' {
                            let m = c[j..to].iter().take_while(|&&x| x == '`').count();
                            if m == n {
                                close = Some(j);
                                break;
                            }
                            j += m;
                        } else {
                            j += 1;
                        }
                    }
                    if let Some(e) = close {
                        let inner: String = c[i + n..e].iter().collect();
                        out.node(Node::Styled(Style::Code, code_words(inner.trim())));
                        i = e + n;
                    } else {
                        for _ in 0..n {
                            out.text("`");
                        }
                        i += n;
                    }
                    continue;
                }
                '*' | '_' | '~' => {
                    let n = c[i..to].iter().take_while(|&&x| x == ch).count();
                    let opens = !(prev.is_alphanumeric()
                        || prev == '_'
                        || prev == '*'
                        || at(i + n).is_whitespace())
                        && at(i + n) != '\0'
                        && ((ch == '~' && n == 2) || (ch != '~' && n <= 3));
                    if opens && let Some(e) = find_close(c, i + n, to, ch, n) {
                        let mut inner = Out::default();
                        self.span(c, i + n, e, line, see, &mut inner);
                        let mut kids = inner.finish();
                        let style = match (ch, n) {
                            ('~', _) => Style::Strike,
                            (_, 2) => Style::Bold,
                            _ => Style::Emphasis,
                        };
                        if n == 3 {
                            kids = vec![Node::Styled(Style::Bold, kids)];
                        }
                        out.node(Node::Styled(style, kids));
                        i = e + n;
                        continue;
                    }
                }
                '<' => {
                    if let Some(n) = self.html(c, i, to, line, see, out) {
                        i = n;
                        continue;
                    }
                }
                '&' => {
                    let e = (i + 1..to.min(i + 12)).find(|&k| c[k] == ';');
                    if let Some(e) = e {
                        let name: String = c[i + 1..e].iter().collect();
                        if let Some(n) = entity(&name) {
                            out.node(n);
                            i = e + 1;
                            continue;
                        }
                    }
                    out.text("&");
                    i += 1;
                    continue;
                }
                '[' => {
                    if let Some((label, url, e)) = md_link(c, i, to) {
                        let mut inner = Out::default();
                        self.span(c, label.0, label.1, line, see, &mut inner);
                        let kids = no_links(inner.finish());
                        if url.contains("://") || url.starts_with("mailto:") {
                            out.node(Node::Url(url, kids));
                        } else {
                            out.node(Node::Ref {
                                target: url
                                    .trim_start_matches(['@', '\\', '#'])
                                    .trim_start_matches("ref ")
                                    .into(),
                                text: Some(kids),
                                line: ln(i),
                            });
                        }
                        i = e;
                        continue;
                    }
                }
                '-' if at(i + 1) == '-' && prev != '-' => {
                    let n = c[i..to].iter().take_while(|&&x| x == '-').count();
                    for _ in 3..n {
                        out.text("-");
                    }
                    out.node(if n == 2 { Node::Ndash } else { Node::Mdash });
                    i += n;
                    continue;
                }
                // Doxygen reads a quoted string as one word: no links, no markup.
                '"' => {
                    let close = (i + 1..to).find(|&k| c[k] == '"' && c[k - 1] != '\\');
                    if let Some(e) = close {
                        let raw: String = c[i..=e].iter().collect();
                        out.text(&raw);
                        i = e + 1;
                        continue;
                    }
                }
                '!' if at(i + 1) == '[' && md_link(c, i + 1, to).is_some() => {
                    self.errors
                        .push((ln(i), "images are not supported in comments".into()));
                }
                '%' if at(i + 1).is_alphabetic() || at(i + 1) == '_' => {
                    let mut j = i + 1;
                    while j < to && (c[j].is_alphanumeric() || c[j] == '_') {
                        j += 1;
                    }
                    out.text(&c[i + 1..j].iter().collect::<String>());
                    i = j;
                    continue;
                }
                '@' | '\\' => {
                    if let Some(n) = self.inline_command(c, i, to, line, see, out) {
                        i = n;
                        continue;
                    }
                }
                _ => {}
            }
            // URLs and mail addresses.
            if let Some(e) = url_end(c, i, to, prev) {
                let u: String = c[i..e].iter().collect();
                out.node(Node::Url(u.clone(), vec![Node::Text(u)]));
                i = e;
                continue;
            }
            if let Some(e) = mail_end(c, i, to).filter(|_| !prev.is_alphanumeric()) {
                let m: String = c[i..e].iter().collect();
                out.node(Node::Url(format!("mailto:{m}"), vec![Node::Text(m)]));
                i = e;
                continue;
            }
            let (mut e, link) = word(c, i, to);
            // Code can start inside a word: non-`NULL`.
            if let Some(p) = c[i + 1..e].iter().position(|x| *x == '`')
                && !c[i + p].is_alphanumeric()
                && c[i + p + 2..to].contains(&'`')
            {
                e = i + 1 + p;
            }
            let w: String = c[i..e].iter().collect();
            if link {
                out.node(Node::Word { text: w, any: see });
            } else {
                out.text(&w);
            }
            i = e;
        }
    }

    fn inline_command(
        &mut self,
        c: &[char],
        i: usize,
        to: usize,
        line: usize,
        see: bool,
        out: &mut Out,
    ) -> Option<usize> {
        let ln = line + c[..i].iter().filter(|&&x| x == '\n').count();
        let next = *c.get(i + 1).filter(|_| i + 1 < to)?;
        if "\\@&$#<>%\".=|:~-+`*_!?()[]".contains(next) && !next.is_alphabetic() {
            if next == '-' && c.get(i + 2) == Some(&'-') {
                out.text("--");
                return Some(i + 3);
            }
            out.text(&next.to_string());
            return Some(i + 2);
        }
        if next == ' ' {
            out.text(" "); // `e.g.\ ` is a full stop that ends no sentence
            return Some(i + 2);
        }
        if !next.is_ascii_alphabetic() {
            out.text(&c[i].to_string());
            return Some(i + 1);
        }
        let mut e = i + 1;
        while e < to && (c[e].is_ascii_alphanumeric() || c[e] == '_') {
            e += 1;
        }
        let name: String = c[i + 1..e].iter().collect();
        let skip = |mut k: usize| {
            while k < to && c[k].is_whitespace() {
                k += 1;
            }
            k
        };
        match name.as_str() {
            "c" | "p" | "a" | "e" | "em" | "b" => {
                let st = skip(e);
                if st >= to {
                    self.warnings
                        .push((ln, format!("`@{name}` without an argument")));
                    return Some(to);
                }
                let mut j = st;
                while j < to && !c[j].is_whitespace() {
                    j += 1;
                }
                // Trailing punctuation is not part of the argument.
                while j > st + 1 && matches!(c[j - 1], '.' | ',' | ';' | ':' | '!' | '?') {
                    j -= 1;
                }
                let open = c[st..j].iter().filter(|&&x| x == '(').count();
                let close = c[st..j].iter().filter(|&&x| x == ')').count();
                if close > open && c[j - 1] == ')' {
                    j -= 1;
                }
                let w: String = c[st..j].iter().collect();
                let style = match name.as_str() {
                    "c" | "p" => Style::Code,
                    "b" => Style::Bold,
                    _ => Style::Emphasis,
                };
                let kids = if style == Style::Code {
                    code_words(&w)
                } else {
                    code_words(&w)
                        .into_iter()
                        .map(|n| match n {
                            Node::Word { text, .. } => Node::Word { text, any: see },
                            n => n,
                        })
                        .collect()
                };
                out.node(Node::Styled(style, kids));
                Some(j)
            }
            "ref" => {
                let st = skip(e);
                let mut j = st;
                while j < to && !c[j].is_whitespace() && !matches!(c[j], ',' | ';' | '"') {
                    j += 1;
                }
                while j > st && matches!(c[j - 1], '.' | ':' | '!' | '?')
                    || j > st && c[j - 1] == ')' && !c[st..j].contains(&'(')
                {
                    j -= 1;
                }
                let target: String = c[st..j].iter().collect();
                let q = skip(j);
                let mut text = None;
                if q < to
                    && c[q] == '"'
                    && let Some(z) = (q + 1..to).find(|&k| c[k] == '"')
                {
                    let mut inner = Out::default();
                    self.span(c, q + 1, z, line, see, &mut inner);
                    text = Some(inner.finish());
                    j = z + 1;
                }
                if target.is_empty() {
                    self.warnings.push((ln, "`@ref` without a target".into()));
                } else {
                    out.node(Node::Ref {
                        target,
                        text,
                        line: ln,
                    });
                }
                Some(j)
            }
            "n" => {
                out.node(Node::Break);
                Some(e)
            }
            "anchor" => {
                let st = skip(e);
                let mut j = st;
                while j < to && !c[j].is_whitespace() {
                    j += 1;
                }
                out.node(Node::Anchor(c[st..j].iter().collect()));
                Some(j)
            }
            "link" => {
                self.errors
                    .push((ln, "documentation command `@link` is not supported".into()));
                Some(e)
            }
            "brief" | "short" | "endinternal" => Some(e),
            _ => {
                self.warnings
                    .push((ln, format!("unknown command `{}{name}` kept as text", c[i])));
                out.text(&format!("{}{name}", c[i]));
                Some(e)
            }
        }
    }

    fn html(
        &mut self,
        c: &[char],
        i: usize,
        to: usize,
        line: usize,
        see: bool,
        out: &mut Out,
    ) -> Option<usize> {
        let end = (i + 1..to).find(|&k| c[k] == '>' || c[k] == '<')?;
        if c[end] != '>' {
            return None;
        }
        let ln = line + c[..i].iter().filter(|&&x| x == '\n').count();
        let tag: String = c[i + 1..end].iter().collect();
        if ["http://", "https://", "ftp://", "mailto:"]
            .iter()
            .any(|p| tag.starts_with(p))
        {
            let shown = tag.trim_start_matches("mailto:").to_string();
            out.node(Node::Url(tag, vec![Node::Text(shown)]));
            return Some(end + 1);
        }
        if tag.contains('@') && !tag.contains(char::is_whitespace) {
            out.node(Node::Url(format!("mailto:{tag}"), vec![Node::Text(tag)]));
            return Some(end + 1);
        }
        // `<dir/file.h>` is a file name between angle brackets.
        if tag.trim_matches('/').contains('/') && !tag.contains(char::is_whitespace) {
            return None;
        }
        let name = tag
            .trim_start_matches('/')
            .split(|ch: char| ch.is_whitespace() || ch == '/')
            .next()?
            .to_ascii_lowercase();
        let style = match name.as_str() {
            "b" | "strong" => Style::Bold,
            "i" | "em" | "dfn" | "var" => Style::Emphasis,
            "tt" | "code" | "kbd" => Style::Code,
            "s" | "strike" | "del" => Style::Strike,
            "u" | "ins" => Style::Underline,
            "sub" => Style::Sub,
            "sup" => Style::Sup,
            "small" => Style::Small,
            "br" => {
                out.node(Node::Break);
                return Some(end + 1);
            }
            "hr" => {
                out.node(Node::Rule);
                return Some(end + 1);
            }
            "a" if tag.starts_with(['a', 'A']) => {
                let href = tag.split_once("href=").map(|x| x.1)?;
                let q = href.chars().next()?;
                let url = if q == '"' || q == '\'' {
                    href[1..].split(q).next()?.to_string()
                } else {
                    href.split_whitespace().next()?.to_string()
                };
                let close = find_str(c, end + 1, to, "</a>")?;
                let mut inner = Out::default();
                self.span(c, end + 1, close, line, see, &mut inner);
                out.node(Node::Url(url, inner.finish()));
                return Some(close + 4);
            }
            "ul" | "ol" | "li" | "p" | "pre" | "table" | "tr" | "td" | "th" | "dl" | "dt"
            | "dd" | "img" | "div" | "span" | "center" | "h1" | "h2" | "h3" | "h4" | "h5"
            | "h6" | "blockquote" | "caption" | "details" | "summary" => {
                self.errors.push((
                    ln,
                    format!("HTML tag `<{tag}>` is not supported in comments"),
                ));
                return Some(end + 1);
            }
            _ => {
                // As in Doxygen, an unknown tag such as `<commit>` is plain text.
                if !tag.starts_with(|ch: char| ch.is_ascii_alphabetic() || ch == '/') {
                    return None;
                }
                out.text(&format!("<{tag}>"));
                return Some(end + 1);
            }
        };
        if tag.starts_with('/') {
            self.warnings
                .push((ln, format!("`<{tag}>` without an opening tag")));
            return Some(end + 1);
        }
        let Some(close) = find_str(c, end + 1, to, &format!("</{name}>")) else {
            self.warnings
                .push((ln, format!("`<{tag}>` is never closed")));
            return Some(end + 1);
        };
        let kids = if style == Style::Code {
            code_words(&c[end + 1..close].iter().collect::<String>())
        } else {
            let mut inner = Out::default();
            self.span(c, end + 1, close, line, see, &mut inner);
            inner.finish()
        };
        out.node(Node::Styled(style, kids));
        Some(close + name.len() + 3)
    }
}

fn push_line(out: &mut Vec<Item>, l: &str, line: usize) {
    let indent = indent_of(l);
    let t = l.trim();
    // Every section command starts its own line.
    if let Some(p) = section_at(t).filter(|&p| p > 0) {
        out.push(Item::Line {
            indent,
            text: t[..p].trim_end().to_string(),
            line,
        });
        push_line(out, &t[p..], line);
        return;
    }
    if t.starts_with(['@', '\\'])
        && command(t).is_some_and(is_section)
        && let Some(p) = section_at(&t[1..]).map(|p| p + 1)
    {
        out.push(Item::Line {
            indent,
            text: t[..p].trim_end().to_string(),
            line,
        });
        push_line(out, &t[p..], line);
        return;
    }
    out.push(Item::Line {
        indent,
        text: t.to_string(),
        line,
    });
}

fn find_str(c: &[char], from: usize, to: usize, pat: &str) -> Option<usize> {
    let p: Vec<char> = pat.chars().collect();
    (from..to.saturating_sub(p.len() - 1)).find(|&k| {
        c[k..k + p.len()]
            .iter()
            .zip(&p)
            .all(|(a, b)| a.eq_ignore_ascii_case(b))
    })
}

fn find_close(c: &[char], from: usize, to: usize, ch: char, n: usize) -> Option<usize> {
    let mut i = from;
    while i < to {
        if c[i] == '`' {
            // Skip code spans.
            if let Some(e) = (i + 1..to).find(|&k| c[k] == '`') {
                i = e + 1;
                continue;
            }
        }
        if c[i] == ch {
            let m = c[i..to].iter().take_while(|&&x| x == ch).count();
            let after = if i + m < to { c[i + m] } else { ' ' };
            if m == n && !c[i - 1].is_whitespace() && !(after.is_alphanumeric() || after == '_') {
                return Some(i);
            }
            i += m;
            continue;
        }
        i += 1;
    }
    None
}

/// Text inside a link is not linked again.
fn no_links(ns: Vec<Node>) -> Vec<Node> {
    ns.into_iter()
        .map(|n| match n {
            Node::Word { text, .. } => Node::Text(text),
            Node::Styled(s, k) => Node::Styled(s, no_links(k)),
            n => n,
        })
        .collect()
}

/// End of a mail address such as `user@example.com` starting at `i`.
fn mail_end(c: &[char], i: usize, to: usize) -> Option<usize> {
    let part = |mut k: usize, extra: &str| {
        while k < to && (c[k].is_ascii_alphanumeric() || c[k] == '_' || extra.contains(c[k])) {
            k += 1;
        }
        k
    };
    let at = part(i, ".+-");
    if at == i || at >= to || c[at] != '@' {
        return None;
    }
    let mut e = part(at + 1, "-");
    let mut dots = 0;
    while e + 1 < to && c[e] == '.' && part(e + 1, "-") > e + 1 {
        e = part(e + 1, "-");
        dots += 1;
    }
    (e > at + 1 && dots > 0).then_some(e)
}

fn md_link(c: &[char], i: usize, to: usize) -> Option<((usize, usize), String, usize)> {
    let close = (i + 1..to).find(|&k| c[k] == ']')?;
    if c.get(close + 1) != Some(&'(') || close + 1 >= to {
        return None;
    }
    let end = (close + 2..to).find(|&k| c[k] == ')')?;
    let url: String = c[close + 2..end].iter().collect();
    // `[text](url "title")`: the title is not printed.
    let url = url.split('"').next()?.trim().to_string();
    (!url.is_empty()).then_some(((i + 1, close), url, end + 1))
}

fn entity(name: &str) -> Option<Node> {
    Some(Node::Text(
        match name {
            "lt" => "<",
            "gt" => ">",
            "amp" => "&",
            "quot" => "\"",
            "apos" => "'",
            "nbsp" => "\u{a0}",
            "ndash" => return Some(Node::Ndash),
            "mdash" => return Some(Node::Mdash),
            _ => return None,
        }
        .into(),
    ))
}

fn url_end(c: &[char], i: usize, to: usize, prev: char) -> Option<usize> {
    if prev.is_alphanumeric() {
        return None;
    }
    let rest = |n: usize| -> String { c[i..to.min(i + n)].iter().collect() };
    let head = rest(8);
    if [
        "http://", "https://", "ftp://", "ftps://", "sftp://", "file://",
    ]
    .iter()
    .any(|p| head.starts_with(p))
    {
        let mut e = i;
        while e < to && !c[e].is_whitespace() && !matches!(c[e], '<' | '>' | '"' | '`' | '{' | '}')
        {
            e += 1;
        }
        while e > i && matches!(c[e - 1], '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*') {
            e -= 1;
        }
        let open = c[i..e].iter().filter(|&&x| x == '(').count();
        let close = c[i..e].iter().filter(|&&x| x == ')').count();
        if close > open && c[e - 1] == ')' {
            e -= 1;
        }
        return Some(e);
    }
    None
}

/// Characters Doxygen keeps together in a word.
fn in_word(ch: char) -> bool {
    !(ch.is_whitespace() || "\\@<>()[]:;?{}&%$#,.\"='".contains(ch))
}

fn id_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_' || ch == '$' || !ch.is_ascii()
}

/// The next word, and whether it can name a symbol. A name only counts if it
/// is the longest match, so `a_t/b_t` and `foo_t*` are plain text.
fn word(c: &[char], i: usize, to: usize) -> (usize, bool) {
    let id = |mut k: usize| {
        if k < to && id_start(c[k]) {
            while k < to && (id_start(c[k]) || c[k].is_ascii_digit()) {
                k += 1;
            }
            Some(k)
        } else {
            None
        }
    };
    let mut plain = i;
    // `--` is a dash even between letters.
    let dash = |k: usize| k > i && c[k] == '-' && k + 1 < to && c[k + 1] == '-';
    while plain < to && in_word(c[plain]) && !dash(plain) {
        plain += 1;
    }
    plain = plain.max(i + 1);
    // [#|::] id ((::|#|.) id)* [ (args) ]
    let mut k = i;
    if c[k] == '#' {
        k += 1;
    } else if c[k] == ':' && k + 1 < to && c[k + 1] == ':' {
        k += 2;
    }
    let mut link = i;
    if let Some(mut e) = id(k) {
        loop {
            let sep = if e + 1 < to && c[e] == ':' && c[e + 1] == ':' {
                2
            } else if e < to && matches!(c[e], '#' | '.') {
                1
            } else {
                break;
            };
            match id(e + sep) {
                Some(n) => e = n,
                None => break,
            }
        }
        if e < to
            && c[e] == '('
            && let Some(z) = call_end(c, e, to)
        {
            e = z;
        }
        link = e;
    }
    // File names: dir/file.h
    let mut f = i;
    let mut dot = false;
    while f < to
        && !dash(f)
        && (c[f].is_ascii_alphanumeric()
            || matches!(c[f], '_' | '-' | '/')
            || (c[f] == '.' && f + 1 < to && c[f + 1].is_ascii_alphanumeric()))
    {
        dot |= c[f] == '.';
        f += 1;
    }
    if dot && f > link {
        link = f;
    }
    if link > i && link >= plain {
        (link, true)
    } else {
        (plain, false)
    }
}

/// End of a parenthesised argument list made of type characters.
fn call_end(c: &[char], open: usize, to: usize) -> Option<usize> {
    let mut depth = 0;
    for k in open..to {
        match c[k] {
            '(' => {
                depth += 1;
                if depth > 2 {
                    return None;
                }
            }
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(k + 1);
                }
            }
            '.' if c[k..to].starts_with(&['.', '.', '.']) || k > 0 && c[k - 1] == '.' => {}
            x if id_start(x)
                || x.is_ascii_digit()
                || x.is_whitespace()
                || ",:<>^*&[]".contains(x) => {}
            _ => return None,
        }
    }
    None
}

/// Code span contents: no markup, but names still link.
fn code_words(s: &str) -> Vec<Node> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Out::default();
    let mut i = 0;
    while i < c.len() {
        if c[i].is_whitespace() {
            while i < c.len() && c[i].is_whitespace() {
                i += 1;
            }
            out.text(" ");
            continue;
        }
        let prev = if i > 0 { c[i - 1] } else { ' ' };
        if let Some(e) = url_end(&c, i, c.len(), prev) {
            let u: String = c[i..e].iter().collect();
            out.node(Node::Url(u.clone(), vec![Node::Text(u)]));
            i = e;
            continue;
        }
        // `%name` prints `name` without a link.
        let quiet = c[i] == '%'
            && c.get(i + 1).is_some_and(|n| n.is_alphabetic() || *n == '_')
            && !(prev.is_alphanumeric() || prev == '"');
        i += usize::from(quiet);
        let (mut e, link) = word(&c, i, c.len());
        // `f(&x)`: only the name links, `&` splits the arguments.
        if link
            && c[i..e].contains(&'&')
            && let Some(p) = c[i..e].iter().position(|x| *x == '(')
        {
            e = i + p;
        }
        let w: String = c[i..e].iter().collect();
        if link && !quiet {
            out.node(Node::Word { text: w, any: true });
        } else {
            out.text(&w);
        }
        i = e;
    }
    out.finish()
}

/// Collects nodes, joining adjacent text.
#[derive(Default)]
struct Out(Vec<Node>);

impl Out {
    fn text(&mut self, s: &str) {
        if let Some(Node::Text(t)) = self.0.last_mut() {
            if s == " " && t.ends_with(' ') {
                return;
            }
            t.push_str(s);
        } else {
            self.0.push(Node::Text(s.to_string()));
        }
    }
    fn node(&mut self, n: Node) {
        if let Node::Text(t) = &n {
            let t = t.clone();
            self.text(&t);
        } else {
            self.0.push(n);
        }
    }
    fn finish(self) -> Vec<Node> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(s: &str) -> Vec<Para> {
        let d = parse(s, 1, 1, 0);
        assert!(d.errors.is_empty(), "{:?}", d.errors);
        d.paras
    }

    #[test]
    fn params_merge_and_text_after_a_section_joins_its_paragraph() {
        let p = one("@param[in] a first\n  more\n@param b second\n@return zero\n\nTail");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].len(), 3);
        let Node::Params { items, .. } = &p[0][0] else {
            panic!("{p:?}")
        };
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].names[0], ("a".into(), Some("in".into())));
        assert!(matches!(&p[0][1], Node::Section { kind, .. } if kind == "return"));
    }

    #[test]
    fn longest_match_decides_links() {
        let words = |s: &str| -> Vec<String> {
            one(s)[0]
                .iter()
                .filter_map(|n| match n {
                    Node::Word { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(words("foo_t bar()"), ["foo_t", "bar()"]);
        assert!(words("a_t/b_t foo_t* x-y").is_empty());
        assert_eq!(words("see git2/blame.h."), ["see", "git2/blame.h"]);
    }

    #[test]
    fn nested_lists() {
        let p = one("Intro:\n- one\n  - sub\n- two\n  more\n\nAfter");
        assert_eq!(p.len(), 2);
        let Some(Node::List { items, .. }) = p[0].last() else {
            panic!("{p:?}")
        };
        assert_eq!(items.len(), 2);
        assert!(matches!(items[0][0].last(), Some(Node::List { .. })));
    }

    #[test]
    fn code_blocks_keep_blank_lines() {
        let p = one("@return x\n@code\nint a;\n\nint b;\n@endcode\n");
        assert_eq!(p.len(), 1);
        assert!(format!("{p:?}").contains("int a;\\n\\nint b;"));
    }

    // The next three record what Doxygen 1.18.0 printed for the same text.
    #[test]
    fn quoted_text_keeps_its_line_break() {
        let p = one("a \"b\n   c\" d");
        assert!(format!("{p:?}").contains("b\\n   c"), "{p:?}");
    }

    #[test]
    fn a_dot_alone_on_a_line_joins_the_next_paragraph() {
        let p = one("one\n.\n\ntwo\n\nthree");
        assert_eq!(p.len(), 2, "{p:?}");
    }

    #[test]
    fn indented_code_is_measured_from_the_line_before() {
        let p = one("a\nb\n\n      x\n    y");
        assert!(p[0].contains(&Node::Verbatim("  x\ny\n".into())), "{p:?}");
        let p = one("@return a\n          more\n\n          text");
        assert!(!format!("{p:?}").contains("Verbatim"), "{p:?}");
    }

    #[test]
    fn unsupported_markup_is_an_error() {
        assert!(parse("| a | b |\n", 3, 3, 0).errors.is_empty());
        assert_eq!(parse("| a | b |\n", 3, 3, 0).warnings[0].0, 3);
        assert_eq!(parse("x\n<table>", 3, 3, 0).errors[0].0, 4);
    }

    #[test]
    fn emphasis_rules() {
        let p = one("a *b c* and snake_case_name and **bold**");
        assert_eq!(
            p[0].iter()
                .filter(|n| matches!(n, Node::Styled(..)))
                .count(),
            2
        );
    }
}
