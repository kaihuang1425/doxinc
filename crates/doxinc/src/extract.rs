//! C declarations from the tree-sitter syntax tree, and the attachment of
//! documentation comments to them.

use crate::comment::{self, Entry, Target};
use crate::config::Config;
use crate::md5;
use crate::model::*;
use crate::preproc;
use tree_sitter::{Node as Ts, Parser};

#[derive(Debug, Clone, PartialEq, Eq)]
struct Tk<'a> {
    s: &'a str,
    /// Whether whitespace precedes the token in the source.
    ws: bool,
}

fn is_word(s: &str) -> bool {
    s.starts_with(|c: char| c.is_alphanumeric() || c == '_' || matches!(c, '$' | '@'))
}

fn toks(s: &str) -> Vec<Tk<'_>> {
    let mut out = Vec::new();
    let mut ws = false;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if c.is_whitespace() {
            ws = true;
            continue;
        }
        let mut end = i + c.len_utf8();
        if is_word(&s[i..]) {
            while let Some(&(j, d)) = it.peek() {
                if !(d.is_alphanumeric() || d == '_' || d == '$') {
                    break;
                }
                end = j + d.len_utf8();
                it.next();
            }
        } else if c == '"' || c == '\'' {
            let mut esc = false;
            for (j, d) in it.by_ref() {
                end = j + d.len_utf8();
                if !esc && d == c {
                    break;
                }
                esc = !esc && d == '\\';
            }
        } else if s[i..].starts_with("...") {
            it.next();
            it.next();
            end = i + 3;
        }
        out.push(Tk { s: &s[i..end], ws });
        ws = false;
    }
    out
}

/// Spacing of `*` differs between Doxygen's `type`, `definition` and `argsstring`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spacing {
    /// `char const *const *`
    Args,
    /// `char const  *const  *`, the form used for variables and definitions.
    Wide,
    /// `char const* const*`, the `definition` of the first variable or typedef.
    Tight,
}

fn join(t: &[Tk], sp: Spacing) -> String {
    let mut out = String::new();
    let mut prev = "";
    let mut in_paren = 0usize;
    for tk in t {
        let s = tk.s;
        let gap: &str = match s {
            "*" => match (prev, sp) {
                ("" | "(" | ",", _) => {
                    if prev == "," {
                        " "
                    } else {
                        ""
                    }
                }
                ("*", Spacing::Tight) if tk.ws => " ",
                ("*", _) => "",
                (_, Spacing::Tight) => "",
                ("const", Spacing::Wide) => "  ",
                _ => " ",
            },
            _ if prev.is_empty() => "",
            _ if prev == "*" && is_word(s) => {
                if sp == Spacing::Tight && in_paren == 0 {
                    " "
                } else {
                    ""
                }
            }
            _ if prev == "," => " ",
            _ if is_word(prev) && is_word(s) => " ",
            _ => "",
        };
        out.push_str(gap);
        out.push_str(s);
        match s {
            "(" => in_paren += 1,
            ")" => in_paren = in_paren.saturating_sub(1),
            _ => {}
        }
        prev = s;
    }
    out
}

/// Collapse whitespace, for initialisers and bit-field widths.
fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Debug, Default, Clone)]
struct Declarator<'a> {
    pointers: Vec<Tk<'a>>,
    name: Option<(&'a str, usize)>,
    arrays: String,
    params: Option<Ts<'a>>,
    /// `(*name)(…)`: the tokens between the parentheses, without the name.
    fn_ptr: Option<Vec<Tk<'a>>>,
    fn_ptr_arrays: String,
    /// Parameters of the function in `int (*f(int a))(char)`.
    inner_params: Option<Ts<'a>>,
    init: Option<String>,
    bits: Option<String>,
}

struct Ex<'a> {
    src: &'a str,
    cfg: &'a Config,
    line_starts: Vec<usize>,
    facts: FileFacts,
    /// Byte extents, parallel to members and compounds, for comment attachment.
    spans: Vec<Entity>,
    /// Numbers of unnamed types by position, and of the members they make.
    unnamed: std::collections::HashMap<(usize, bool), usize>,
    next_unnamed: usize,
    /// Member that shows an unnamed struct, such as `u` or `__unnamed0__`.
    labels: std::collections::HashMap<usize, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum What {
    Member(usize),
    Value(usize, usize),
    Compound(usize),
    Param(usize, usize),
}

#[derive(Debug, Clone, Copy)]
struct Entity {
    what: What,
    start: usize,
    end: usize,
}

struct Base<'a> {
    words: Vec<Tk<'a>>,
    is_static: bool,
    is_extern: bool,
    is_inline: bool,
    is_typedef: bool,
    /// Set when the specifier has a body: the compound or enum it defined.
    defined: Option<Defined>,
    last_word_at: usize,
}

#[derive(Debug, Clone)]
enum Defined {
    Compound { index: usize, anonymous: bool },
    Enum { member: usize, anonymous: bool },
}

impl<'a> Ex<'a> {
    fn text(&self, n: Ts) -> &'a str {
        &self.src[n.byte_range()]
    }

    fn line_col(&self, at: usize) -> (usize, usize) {
        let l = self.line_starts.partition_point(|&s| s <= at);
        let col = self.src[self.line_starts[l - 1]..at].chars().count() + 1;
        (l, col)
    }

    fn line(&self, at: usize) -> usize {
        self.line_col(at).0
    }

    fn error(&mut self, at: usize, msg: impl Into<String>) {
        let l = self.line(at);
        self.facts.errors.push((l, msg.into()));
    }

    /// Number the unnamed types below `parent`, and the unnamed members they
    /// make, in Doxygen's order: a whole body first, then the bodies inside it.
    /// `typedef struct { … } name;` takes no number.
    fn number_unnamed(&mut self, parent: Ts<'a>, in_struct: bool) {
        let mut bodies = Vec::new();
        self.number_level(parent, in_struct, &mut bodies);
        for b in bodies {
            self.number_unnamed(b, true);
        }
    }

    fn number_level(&mut self, parent: Ts<'a>, in_struct: bool, bodies: &mut Vec<Ts<'a>>) {
        let mut c = parent.walk();
        for n in parent.children(&mut c) {
            let spec = match n.kind() {
                "struct_specifier" | "union_specifier" | "enum_specifier" => Some(n),
                "linkage_specification" => {
                    if let Some(b) = n.child_by_field_name("body") {
                        self.number_level(b, in_struct, bodies);
                    }
                    None
                }
                _ => n.child_by_field_name("type"),
            };
            let Some(spec) = spec.filter(|s| s.kind().ends_with("_specifier")) else {
                continue;
            };
            let Some(body) = spec.child_by_field_name("body") else {
                continue;
            };
            let unnamed = spec.child_by_field_name("name").is_none();
            let is_enum = spec.kind() == "enum_specifier";
            if unnamed && n.kind() != "type_definition" {
                self.unnamed
                    .insert((spec.start_byte(), false), self.next_unnamed);
                self.next_unnamed += 1;
                if in_struct && !is_enum && n.child_by_field_name("declarator").is_none() {
                    self.unnamed
                        .insert((spec.start_byte(), true), self.next_unnamed);
                    self.next_unnamed += 1;
                }
            }
            if !is_enum {
                bodies.push(body);
            }
        }
    }

    /// Doxygen's name for the unnamed type at `at`, or for the member it makes.
    fn unnamed_name(&mut self, at: usize, member: bool) -> String {
        let n = *self.unnamed.entry((at, member)).or_insert_with(|| {
            self.next_unnamed += 1;
            self.next_unnamed - 1
        });
        md5::octal_name(&format!("{}:{n}", self.facts.shown))
    }

    fn scoped(&self, scope: Option<usize>, name: &str) -> String {
        scope.map_or_else(
            || name.to_string(),
            |i| format!("{}::{name}", self.facts.compounds[i].name),
        )
    }

    fn items(&mut self, parent: Ts<'a>, scope: Option<usize>) {
        let mut c = parent.walk();
        let kids: Vec<Ts> = parent.children(&mut c).collect();
        let mut i = 0;
        while i < kids.len() {
            let n = kids[i];
            i += 1;
            if n.is_error() || n.is_missing() {
                self.syntax_error(n);
                continue;
            }
            match n.kind() {
                "declaration" | "type_definition" | "field_declaration" => {
                    if n.has_error() {
                        self.syntax_error(n);
                    } else {
                        self.declaration(n, n.start_byte(), n.end_byte(), scope);
                    }
                }
                "function_definition" => self.function_definition(n, scope),
                "struct_specifier" | "union_specifier" | "enum_specifier" => {
                    let end = kids
                        .get(i)
                        .filter(|k| k.kind() == ";")
                        .map_or(n.end_byte(), Ts::end_byte);
                    if n.has_error() {
                        self.syntax_error(n);
                    } else {
                        self.bare_type(n, end, scope);
                    }
                }
                "linkage_specification" => {
                    if let Some(b) = n.child_by_field_name("body") {
                        if b.kind() == "declaration_list" {
                            self.items(b, scope);
                        } else {
                            self.declaration(b, b.start_byte(), b.end_byte(), scope);
                        }
                    }
                }
                "comment" | ";" | "{" | "}" | "static_assert_declaration" => {}
                // `;` alone, or a bare macro name that expands to nothing useful.
                "expression_statement" if self.text(n).trim() == ";" => {}
                "attributed_statement" => {}
                _ if n.is_named() => self.syntax_error(n),
                _ => {}
            }
        }
    }

    fn syntax_error(&mut self, n: Ts<'a>) {
        // Name the innermost error, which is usually the useful position.
        let mut at = n;
        'down: loop {
            let mut c = at.walk();
            for k in at.children(&mut c) {
                if k.is_error() || k.is_missing() || k.has_error() {
                    at = k;
                    continue 'down;
                }
            }
            break;
        }
        let shown: String = squeeze(self.text(if at.is_missing() { n } else { at }))
            .chars()
            .take(60)
            .collect();
        let first: String = squeeze(self.text(n)).chars().take(60).collect();
        self.error(
            at.start_byte(),
            format!(
                "cannot parse `{shown}` in `{first}`; an unexpanded macro needs a PREDEFINED entry"
            ),
        );
    }

    /// `struct s { … };` or `enum e { … };` without declarators.
    fn bare_type(&mut self, n: Ts<'a>, end: usize, scope: Option<usize>) {
        if n.child_by_field_name("body").is_none() {
            return; // forward declaration
        }
        let start = n.start_byte();
        let d = self.define_type(n, start, end, scope, None);
        // An unnamed member of a struct also yields an anonymous variable.
        if let (
            Some(Defined::Compound {
                index,
                anonymous: true,
            }),
            Some(_),
        ) = (&d, scope)
        {
            let index = *index;
            self.anonymous_member(index, start, n, scope, end);
        }
    }

    fn anonymous_member(
        &mut self,
        index: usize,
        at: usize,
        n: Ts<'a>,
        scope: Option<usize>,
        end: usize,
    ) {
        let name = self.unnamed_name(at, true);
        let c = &self.facts.compounds[index];
        let kind = c.kind.xml();
        let ty = format!("{kind} {}", c.name);
        let unnamed = self
            .labels
            .iter()
            .filter(|(i, l)| {
                self.facts.compounds[**i].parent == scope && l.starts_with("__unnamed")
            })
            .count();
        self.labels.insert(index, format!("__unnamed{unnamed}__"));
        let brace = self.src[..n.end_byte()]
            .rfind('}')
            .unwrap_or(n.start_byte());
        let (line, col) = self.line_col(brace);
        let definition = format!("{ty} {}", self.scoped(scope, &name));
        self.push_member(
            Member {
                kind: MemberKind::Variable,
                name,
                ty,
                definition,
                args: String::new(),
                loc: Loc {
                    line,
                    col,
                    body: None,
                    declaration: false,
                },
                scope,
                ..blank_member()
            },
            n.end_byte(),
            end,
        );
    }

    /// Doxygen shows an unnamed struct as `outer::[struct].member`, and one
    /// inside that as `outer::[struct].member.inner`.
    fn show_unnamed(&mut self) {
        for i in 0..self.facts.compounds.len() {
            let c = &self.facts.compounds[i];
            let own = c.name.rsplit("::").next().unwrap_or("").to_string();
            let kind = c.kind.xml();
            let mut up = c.parent;
            let shown = if let Some(label) = self.labels.get(&i) {
                let mut path = vec![label.as_str()];
                while let Some((l, p)) = up.and_then(|p| Some((self.labels.get(&p)?, p))) {
                    path.push(l);
                    up = self.facts.compounds[p].parent;
                }
                path.reverse();
                format!("[{kind}].{}", path.join("."))
            } else {
                own
            };
            self.facts.compounds[i].shown = match up {
                Some(p) => format!("{}::{shown}", self.facts.compounds[p].shown),
                None => shown,
            };
        }
    }

    fn push_member(&mut self, m: Member, start: usize, end: usize) -> usize {
        let i = self.facts.members.len();
        self.facts.members.push(m);
        self.spans.push(Entity {
            what: What::Member(i),
            start,
            end,
        });
        i
    }

    /// Record a struct, union or enum body. `alias` names an anonymous typedef.
    fn define_type(
        &mut self,
        n: Ts<'a>,
        start: usize,
        end: usize,
        scope: Option<usize>,
        alias: Option<&str>,
    ) -> Option<Defined> {
        let body = n.child_by_field_name("body")?;
        let tag = n
            .child_by_field_name("name")
            .map(|t| self.text(t).to_string());
        let anonymous = tag.is_none();
        let own = match tag {
            Some(t) => t,
            None => match alias {
                Some(a) => a.to_string(),
                None => self.unnamed_name(n.start_byte(), false),
            },
        };
        let name = self.scoped(scope, &own);
        let (line, col) = self.line_col(start);
        let loc = Loc {
            line,
            col,
            body: Some((
                self.line(body.start_byte()),
                self.line(n.end_byte() - 1) as i64,
            )),
            declaration: false,
        };
        if n.kind() == "enum_specifier" {
            let member = self.push_member(
                Member {
                    kind: MemberKind::Enum,
                    name: own,
                    definition: name,
                    loc,
                    scope,
                    ..blank_member()
                },
                start,
                end,
            );
            let mut c = body.walk();
            for e in body.named_children(&mut c) {
                if e.kind() != "enumerator" {
                    if e.kind() != "comment" {
                        self.syntax_error(e);
                    }
                    continue;
                }
                let vname = e
                    .child_by_field_name("name")
                    .map_or(String::new(), |k| self.text(k).to_string());
                let init = e
                    .child_by_field_name("value")
                    .map(|v| format!("= {}", squeeze(self.text(v))));
                let k = self.facts.members[member].values.len();
                self.facts.members[member].values.push(EnumValue {
                    name: vname,
                    init,
                    docs: Docs::default(),
                });
                self.spans.push(Entity {
                    what: What::Value(member, k),
                    start: e.start_byte(),
                    end: e.end_byte(),
                });
            }
            return Some(Defined::Enum { member, anonymous });
        }
        let kind = if n.kind() == "union_specifier" {
            CompoundKind::Union
        } else {
            CompoundKind::Struct
        };
        let index = self.facts.compounds.len();
        let shown = scope.map_or_else(
            || own.clone(),
            |s| format!("{}::{own}", self.facts.compounds[s].shown),
        );
        self.facts.compounds.push(Compound {
            kind,
            name,
            shown,
            parent: scope,
            docs: Docs::default(),
            loc,
            group: None,
        });
        self.spans.push(Entity {
            what: What::Compound(index),
            start,
            end,
        });
        self.items(body, Some(index));
        Some(Defined::Compound { index, anonymous })
    }

    fn function_definition(&mut self, n: Ts<'a>, scope: Option<usize>) {
        let Some(body) = n.child_by_field_name("body") else {
            return;
        };
        // Only the part before the body has to parse.
        let mut c = n.walk();
        let bad = n
            .children(&mut c)
            .any(|k| k.id() != body.id() && (k.is_error() || k.is_missing() || k.has_error()));
        if bad {
            self.syntax_error(n);
            return;
        }
        let first = self.facts.members.len();
        self.declaration(n, n.start_byte(), n.end_byte(), scope);
        let lines = (
            self.line(body.start_byte()),
            self.line(body.end_byte() - 1) as i64,
        );
        for m in &mut self.facts.members[first..] {
            if m.kind == MemberKind::Function {
                m.loc.body = Some((m.loc.line, lines.1));
                m.loc.declaration = false;
            }
        }
    }

    fn declaration(&mut self, n: Ts<'a>, start: usize, end: usize, scope: Option<usize>) {
        // Collect declarators first: an anonymous struct takes the typedef's name.
        let mut c = n.walk();
        let mut declarators: Vec<Declarator<'a>> = Vec::new();
        let mut spec: Vec<Ts<'a>> = Vec::new();
        let kids: Vec<Ts<'a>> = n.children(&mut c).collect();
        let body = n.child_by_field_name("body").map(|b| b.id());
        for (i, k) in kids.iter().enumerate() {
            if Some(k.id()) == body {
                continue;
            }
            match n.field_name_for_child(i as u32) {
                Some("declarator") => {
                    let mut d = Declarator::default();
                    self.declarator(*k, &mut d);
                    declarators.push(d);
                }
                _ if k.kind() == "bitfield_clause" => {
                    let bits = self.text(*k).trim_start_matches(':').to_string();
                    if declarators.is_empty() {
                        return; // unnamed padding field
                    }
                    if let Some(d) = declarators.last_mut() {
                        d.bits = Some(format!(" {}", squeeze(&bits)));
                    }
                }
                _ if matches!(k.kind(), ";" | "," | "comment") => {}
                _ if k.is_error() || k.is_missing() => {
                    self.syntax_error(*k);
                    return;
                }
                _ => spec.push(*k),
            }
        }
        let is_typedef =
            n.kind() == "type_definition" || spec.iter().any(|k| self.text(*k) == "typedef");
        let alias = declarators
            .first()
            .filter(|d| is_typedef && d.params.is_none())
            .and_then(|d| d.name)
            .map(|(s, _)| s);

        let mut base = Base {
            words: Vec::new(),
            is_static: false,
            is_extern: false,
            is_inline: false,
            is_typedef,
            defined: None,
            last_word_at: start,
        };
        for k in spec {
            match k.kind() {
                "struct_specifier" | "union_specifier" | "enum_specifier" => {
                    base.last_word_at = k.start_byte();
                    base.defined = self.define_type(k, start, end, scope, alias);
                    let kw = self.text(k.child(0).unwrap_or(k));
                    base.words.push(Tk { s: kw, ws: true });
                    if let Some(name) = k.child_by_field_name("name") {
                        base.last_word_at = name.start_byte();
                        base.words.push(Tk {
                            s: self.text(name),
                            ws: true,
                        });
                    }
                }
                "attribute_specifier"
                | "ms_declspec_modifier"
                | "attribute_declaration"
                | "ms_call_modifier" => {}
                _ => {
                    for t in toks(self.text(k)) {
                        match t.s {
                            "static" => base.is_static = true,
                            "extern" => base.is_extern = true,
                            "inline" | "__inline" | "__inline__" | "__forceinline" => {
                                base.is_inline = true;
                            }
                            "typedef" | "register" | "_Noreturn" | "__extension__" => {}
                            _ => {
                                let off = t.s.as_ptr() as usize - self.src.as_ptr() as usize;
                                base.last_word_at = off;
                                base.words.push(t);
                            }
                        }
                    }
                }
            }
        }
        if declarators.is_empty() {
            if let (
                Some(Defined::Compound {
                    index,
                    anonymous: true,
                }),
                Some(_),
            ) = (base.defined.clone(), scope)
            {
                let at = n
                    .child_by_field_name("type")
                    .map_or(start, |t| t.start_byte());
                self.anonymous_member(index, at, n, scope, end);
            }
            return;
        }
        // The specifier text for a type defined right here is its qualified name.
        let defined_name = match &base.defined {
            Some(Defined::Compound { index, .. }) => Some((
                self.facts.compounds[*index].kind.xml(),
                self.facts.compounds[*index].name.clone(),
            )),
            Some(Defined::Enum { member, .. }) => {
                Some(("enum", self.facts.members[*member].definition.clone()))
            }
            None => None,
        };
        for (i, d) in declarators.into_iter().enumerate() {
            let Some((name, name_at)) = d.name else {
                self.error(start, "declarator without a name");
                continue;
            };
            let absorbed = i == 0
                && is_typedef
                && matches!(
                    base.defined,
                    Some(
                        Defined::Compound {
                            anonymous: true,
                            ..
                        } | Defined::Enum {
                            anonymous: true,
                            ..
                        }
                    )
                );
            if absorbed {
                continue; // `typedef struct { … } name;` only defines the struct
            }
            if let (
                Some(Defined::Compound {
                    index,
                    anonymous: true,
                }),
                false,
            ) = (&base.defined, is_typedef)
            {
                self.labels
                    .entry(*index)
                    .or_insert_with(|| name.to_string());
            }
            let m = self.member(&base, &defined_name, &d, name, name_at, i > 0, scope);
            self.push_member(m, start, end);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn member(
        &mut self,
        base: &Base<'a>,
        defined: &Option<(&'static str, String)>,
        d: &Declarator<'a>,
        name: &str,
        name_at: usize,
        later: bool,
        scope: Option<usize>,
    ) -> Member {
        let mut words = base.words.clone();
        let qualified;
        if let Some((kw, n)) = defined {
            qualified = n.clone();
            // The qualified name replaces the tag.
            words.retain(|t| !matches!(t.s, "struct" | "union" | "enum") && is_word(t.s));
            words.retain(|t| !qualified.ends_with(t.s) || matches!(t.s, "const" | "volatile"));
            words.push(Tk { s: kw, ws: true });
        } else {
            qualified = String::new();
        }
        let spell = |sp: Spacing| {
            let mut t = words.clone();
            if !qualified.is_empty() {
                t.push(Tk {
                    s: &qualified,
                    ws: true,
                });
            }
            t.extend(d.pointers.iter().cloned());
            join(&t, sp)
        };
        let has_params = d.params.is_some();
        let is_fn_ptr = d.fn_ptr.is_some();
        let qname = self.scoped(scope, name);
        let params = d.params.map(|p| self.params(p)).unwrap_or_default();
        let args = d.params.map(|_| args_string(&params)).unwrap_or_default();
        let (line, name_col) = self.line_col(name_at);
        let mut m = blank_member();
        m.name = name.to_string();
        m.scope = scope;
        m.init.clone_from(&d.init);
        m.bitfield.clone_from(&d.bits);
        m.is_static = base.is_static;
        m.is_extern = base.is_extern;
        m.is_inline = base.is_inline;
        m.loc = Loc {
            line,
            col: name_col,
            body: None,
            declaration: false,
        };
        let one_line = |l: usize| Some((l, -1));

        if let Some(inner) = &d.fn_ptr {
            let ret = spell(Spacing::Args);
            let mut stars = join(inner, Spacing::Args);
            if let Some(p) = d.inner_params {
                // `int (*f(int a))(char)`: Doxygen reports a variable of this type.
                stars = format!("({stars}){args}");
                m.kind = MemberKind::Variable;
                m.ty = format!("{ret}{stars}");
                let own = self.params(p);
                m.args = args_string(&own);
                m.params = Vec::new();
            } else if d.fn_ptr_arrays.is_empty() {
                m.ty = format!("{ret}({stars})");
                m.args = args;
            } else {
                m.ty = format!("{ret}({stars}");
                m.args = format!("{}){args}", d.fn_ptr_arrays);
            }
            // Doxygen points at the last word of the return type here.
            let (l, c) = self.line_col(base.last_word_at);
            m.loc.line = l;
            m.loc.col = c;
            m.loc.body = one_line(l);
            m.definition = if base.is_typedef {
                m.kind = MemberKind::Typedef;
                format!("typedef {} {qname}{}", m.ty, m.args)
            } else {
                m.kind = MemberKind::Variable;
                format!("{} {qname}{}", m.ty, m.args)
            };
        } else if has_params && !base.is_typedef {
            m.kind = MemberKind::Function;
            m.ty = spell(Spacing::Args);
            let st = if base.is_static { "static " } else { "" };
            m.definition = format!("{st}{} {qname}", spell(Spacing::Wide));
            m.args = args;
            m.params = params;
            m.loc.declaration = true;
            m.is_extern = base.is_extern;
        } else {
            m.kind = if base.is_typedef {
                MemberKind::Typedef
            } else {
                MemberKind::Variable
            };
            m.args = if has_params { args } else { d.arrays.clone() };
            m.ty = spell(if later { Spacing::Args } else { Spacing::Wide });
            let shown = if later || has_params {
                m.ty.clone()
            } else {
                spell(Spacing::Tight)
            };
            let td = if base.is_typedef { "typedef " } else { "" };
            m.definition = format!("{td}{shown} {qname}{}", m.args);
            if base.is_extern && !base.is_typedef {
                m.loc.declaration = true;
            } else if base.defined.is_none() {
                m.loc.body = one_line(line);
            }
        }
        debug_assert!(is_fn_ptr || !m.ty.is_empty() || base.words.is_empty());
        m
    }

    fn declarator(&mut self, n: Ts<'a>, d: &mut Declarator<'a>) {
        match n.kind() {
            "identifier" | "field_identifier" | "type_identifier" | "primitive_type" => {
                d.name = Some((self.text(n), n.start_byte()));
            }
            "init_declarator" => {
                if let Some(k) = n.child_by_field_name("declarator") {
                    self.declarator(k, d);
                }
                if let Some(v) = n.child_by_field_name("value") {
                    d.init = Some(format!("= {}", squeeze(self.text(v))));
                }
            }
            "pointer_declarator" => {
                let inner = n.child_by_field_name("declarator");
                let stop = inner.map_or(n.end_byte(), |k| k.start_byte());
                let own = toks(&self.src[n.start_byte()..stop]);
                d.pointers
                    .extend(own.into_iter().filter(|t| !t.s.starts_with("__")));
                if let Some(k) = inner {
                    self.declarator(k, d);
                }
            }
            "array_declarator" => {
                let inner = n.child_by_field_name("declarator");
                if let Some(k) = inner {
                    self.declarator(k, d);
                    let dims: String = join_dims(&self.src[k.end_byte()..n.end_byte()]);
                    d.arrays.push_str(&dims);
                }
            }
            "function_declarator" => {
                let inner = n.child_by_field_name("declarator");
                let params = n.child_by_field_name("parameters");
                let Some(k) = inner else {
                    return;
                };
                if k.kind() == "parenthesized_declarator" {
                    let mut sub = Declarator::default();
                    let mut c = k.walk();
                    let named: Vec<Ts<'a>> = k.named_children(&mut c).collect();
                    for x in named {
                        if !matches!(x.kind(), "comment" | "ms_call_modifier") {
                            self.declarator(x, &mut sub);
                        }
                    }
                    d.name = sub.name;
                    if sub.pointers.is_empty() {
                        // `int (name)(int)`: parentheses only.
                        d.params = params;
                    } else {
                        d.fn_ptr = Some(sub.pointers);
                        d.fn_ptr_arrays = sub.arrays;
                        d.inner_params = sub.params;
                        d.params = params;
                    }
                } else {
                    self.declarator(k, d);
                    d.params = params;
                }
            }
            "parenthesized_declarator" => {
                let mut c = n.walk();
                let named: Vec<Ts<'a>> = n.named_children(&mut c).collect();
                let mut sub = Declarator::default();
                for x in named {
                    self.declarator(x, &mut sub);
                }
                if sub.pointers.is_empty() {
                    *d = Declarator {
                        pointers: d.pointers.clone(),
                        ..sub
                    };
                } else {
                    d.name = sub.name;
                    self.error(
                        n.start_byte(),
                        "pointer-to-array declarators are not supported",
                    );
                }
            }
            "attributed_declarator" => {
                if let Some(k) = n.named_child(0) {
                    self.declarator(k, d);
                }
            }
            other => {
                let k = other.to_string();
                self.error(n.start_byte(), format!("unsupported declarator `{k}`"));
            }
        }
    }

    fn params(&mut self, list: Ts<'a>) -> Vec<Param> {
        let mut c = list.walk();
        let kids: Vec<Ts<'a>> = list.children(&mut c).collect();
        let mut out = Vec::new();
        for k in kids {
            match k.kind() {
                "(" | ")" | "," | "comment" => {}
                "variadic_parameter" | "..." => out.push(Param {
                    ty: "...".into(),
                    ..Param::default()
                }),
                "parameter_declaration" => {
                    // Parameters are made before the member they belong to.
                    self.spans.push(Entity {
                        what: What::Param(self.facts.members.len(), out.len()),
                        start: k.start_byte(),
                        end: k.end_byte(),
                    });
                    out.push(self.param(k));
                }
                "identifier" => out.push(Param {
                    ty: self.text(k).to_string(),
                    ..Param::default()
                }),
                other => {
                    let o = other.to_string();
                    self.error(k.start_byte(), format!("unsupported parameter `{o}`"));
                }
            }
        }
        out
    }

    fn param(&mut self, p: Ts<'a>) -> Param {
        let decl = p.child_by_field_name("declarator");
        // The name is the innermost identifier of the declarator, if any.
        let mut name = None;
        let mut fn_ptr = false;
        let mut at = decl;
        while let Some(n) = at {
            match n.kind() {
                "identifier" => {
                    name = Some(n);
                    break;
                }
                "function_declarator" | "abstract_function_declarator" => fn_ptr = true,
                _ => {}
            }
            at = n.child_by_field_name("declarator").or_else(|| {
                let mut c = n.walk();
                n.named_children(&mut c)
                    .find(|k| k.kind().ends_with("declarator") || k.kind() == "identifier")
            });
        }
        let pointer_to_array = !fn_ptr && {
            let t = self.text(p);
            t.contains("(*") || t.contains("( *")
        };
        let whole = p.byte_range();
        let Some(nm) = name else {
            let ty = join(&toks(&self.src[whole]), Spacing::Args);
            // `int[3]` without a name keeps its brackets as an array.
            if !fn_ptr && let Some(b) = ty.find('[') {
                return Param {
                    array: Some(ty[b..].to_string()),
                    ty: ty[..b].to_string(),
                    ..Param::default()
                };
            }
            return Param {
                ty,
                ..Param::default()
            };
        };
        let before = &self.src[whole.start..nm.start_byte()];
        let after = &self.src[nm.end_byte()..whole.end];
        let nm = Some(self.text(nm).to_string());
        if fn_ptr || pointer_to_array {
            // `int(*)(int, void *)` as the type; the name moves out of it.
            let head = join(&toks(before), Spacing::Args);
            let tail = join(&toks(after), Spacing::Args);
            return Param {
                ty: format!("{head}{tail}"),
                name: nm,
                ..Param::default()
            };
        }
        let arr = join_dims(after);
        Param {
            ty: join(&toks(before), Spacing::Args),
            name: nm,
            array: (!arr.is_empty()).then_some(arr),
            ..Param::default()
        }
    }
}

fn join_dims(s: &str) -> String {
    let t = toks(s);
    let mut out = String::new();
    let mut prev = "";
    for tk in &t {
        if is_word(prev) && is_word(tk.s) || tk.ws && !matches!(tk.s, "[" | "]") && prev != "[" {
            out.push(' ');
        }
        out.push_str(tk.s);
        prev = tk.s;
    }
    out
}

/// Doxygen's `argsstring`.
fn args_string(ps: &[Param]) -> String {
    let mut out = String::from("(");
    for (i, p) in ps.iter().enumerate() {
        if i > 0 {
            out.push_str(if p.ty == "..." { "," } else { ", " });
        }
        match &p.name {
            Some(n) => {
                if let Some(k) = p.ty.find("(*").filter(|_| p.ty.ends_with(')')) {
                    // Put the name back inside `(*…)`.
                    let close = k + p.ty[k..].find(')').unwrap_or(1);
                    out.push_str(&p.ty[..close]);
                    if p.ty[..close].ends_with(|c: char| c.is_alphanumeric()) {
                        out.push(' ');
                    }
                    out.push_str(n);
                    out.push_str(&p.ty[close..]);
                } else if let Some(k) = p.ty.find("(*)[") {
                    out.push_str(&p.ty[..k + 2]);
                    out.push_str(n);
                    out.push_str(&p.ty[k + 2..]);
                } else {
                    out.push_str(&p.ty);
                    if !p.ty.ends_with('*') {
                        out.push(' ');
                    }
                    out.push_str(n);
                }
            }
            None => out.push_str(&p.ty),
        }
        if let Some(a) = &p.array {
            out.push_str(a);
        }
    }
    out.push(')');
    out
}

fn blank_member() -> Member {
    Member {
        kind: MemberKind::Variable,
        name: String::new(),
        ty: String::new(),
        definition: String::new(),
        args: String::new(),
        params: Vec::new(),
        init: None,
        bitfield: None,
        is_static: false,
        is_extern: false,
        is_inline: false,
        values: Vec::new(),
        docs: Docs::default(),
        loc: Loc::default(),
        scope: None,
        group: None,
        member_group: None,
    }
}

/// Extract the facts of one file from its preprocessed text.
pub fn run(cfg: &Config, shown: &str, pre: &preproc::Output) -> FileFacts {
    let comments = comment::find(&pre.text);
    // The parser never sees comments, so their contents cannot disturb it.
    let mut bare = pre.text.clone().into_bytes();
    for c in &comments {
        for b in &mut bare[c.start..c.end] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
    }
    let bare = String::from_utf8(bare).expect("blanking whole comments keeps UTF-8 valid");
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c::LANGUAGE.into())
        .expect("the pinned grammar matches the pinned parser");
    let tree = parser.parse(&bare, None).expect("no timeout is set");

    let mut line_starts = vec![0];
    line_starts.extend(bare.match_indices('\n').map(|(i, _)| i + 1));
    let mut ex = Ex {
        src: &bare,
        cfg,
        line_starts,
        facts: FileFacts {
            shown: shown.to_string(),
            includes: pre.includes.clone(),
            errors: pre.errors.clone(),
            ..FileFacts::default()
        },
        spans: Vec::new(),
        unnamed: std::collections::HashMap::new(),
        next_unnamed: 0,
        labels: std::collections::HashMap::new(),
    };
    ex.number_unnamed(tree.root_node(), false);
    ex.items(tree.root_node(), None);
    ex.show_unnamed();
    for d in &pre.defines {
        let mut m = blank_member();
        m.kind = MemberKind::Define;
        m.name.clone_from(&d.name);
        m.definition = format!("#define {}", d.name);
        if let Some(ps) = &d.params {
            let mut a = String::from("(");
            for (i, p) in ps.iter().enumerate() {
                if i > 0 {
                    a.push_str(if p == "..." { "," } else { ", " });
                }
                a.push_str(p);
            }
            a.push(')');
            m.args = a;
            // `M()` has one empty parameter in Doxygen's output.
            let none = [String::new()];
            m.params = if ps.is_empty() { &none[..] } else { &ps[..] }
                .iter()
                .map(|p| Param {
                    name: (!p.is_empty()).then(|| p.clone()),
                    ..Param::default()
                })
                .collect();
        }
        let body = d.body.trim();
        m.init = (!body.is_empty()).then(|| body.to_string());
        let last = if d.end_line > d.line {
            d.end_line as i64
        } else {
            -1
        };
        m.loc = Loc {
            line: d.line,
            col: d.col,
            body: Some((d.line, last)),
            declaration: false,
        };
        ex.push_member(m, d.start, d.end);
    }
    attach(&mut ex, comments);
    let mut facts = ex.facts;
    merge_redeclarations(&mut facts);
    facts
}

/// A repeated declaration in one file is one symbol: the first keeps its
/// signature and the documentation is combined.
fn merge_redeclarations(f: &mut FileFacts) {
    let mut first: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut out: Vec<Member> = Vec::with_capacity(f.members.len());
    for m in std::mem::take(&mut f.members) {
        if m.kind == MemberKind::Function && m.scope.is_none() {
            let types: Vec<String> = m
                .params
                .iter()
                .map(|p| format!("{}{}", p.ty, p.array.as_deref().unwrap_or("")))
                .collect();
            let key = format!("{}({})", m.name, types.join(","));
            if let Some(&i) = first.get(&key) {
                merge_docs(&mut out[i].docs, m.docs);
                // The latest declaration names the parameters.
                for (p, q) in out[i].params.iter_mut().zip(m.params) {
                    if q.name.is_some() {
                        p.name = q.name;
                    }
                    p.docs.extend(q.docs);
                }
                if out[i].group.is_none() {
                    out[i].group = m.group;
                }
                if m.loc.body.is_some() {
                    out[i].loc.body = m.loc.body;
                }
                continue;
            }
            first.insert(key, out.len());
        }
        out.push(m);
    }
    f.members = out;
}

/// Documentation on its way to the declaration it describes.
#[derive(Debug, Clone)]
struct Attached {
    what: What,
    docs: Docs,
    /// Source of `docs`; the details start at byte `split`.
    text: String,
    split: usize,
    line: usize,
}

impl Attached {
    /// Add a further comment for the same declaration. Once there is a brief,
    /// Doxygen adds the whole text of later comments to the details, in the
    /// paragraph that comes last.
    fn append(&mut self, d: Attached) {
        self.docs.ingroups.extend(d.docs.ingroups.iter().cloned());
        let mut numbers = Vec::new();
        if self.docs.brief.is_empty() {
            for part in [&self.docs.detail, &d.docs.detail] {
                xref_numbers(part, &mut numbers);
            }
            self.docs.brief = d.docs.brief;
            let first = self.text.split_off(self.split);
            let (brief, more) = d.text.split_at(d.split);
            self.split = d.split;
            self.text = if first.trim().is_empty() {
                d.text
            } else {
                format!(
                    "{brief}{}\n\n{}",
                    first.trim_end(),
                    more.trim_start_matches('\n')
                )
            };
        } else {
            for part in [&self.docs.detail, &d.docs.brief, &d.docs.detail] {
                xref_numbers(part, &mut numbers);
            }
            self.text
                .truncate(self.text.trim_end().len().max(self.split));
            self.text.push('\n');
            self.text.push_str(&d.text);
        }
        let detail = &self.text[self.split..];
        let mut doc =
            crate::doc::parse(detail, self.line, self.line, crate::doc::min_indent(detail));
        let mut numbers = numbers.into_iter();
        set_xref_numbers(&mut doc.paras, &mut numbers);
        self.docs.detail = doc.paras;
    }
}

/// Parse the documentation comments of a file, by offset, and number the
/// entries that Doxygen collects on pages such as `deprecated`. It reads the
/// bodies of structs and enums after the rest of the file, so numbers follow
/// that order.
fn parse_comments(
    ex: &mut Ex,
    comments: &[comment::Comment],
) -> std::collections::HashMap<usize, Vec<Entry>> {
    let mut out = Vec::new();
    let mut hidden = 0;
    for c in comments.iter().filter(|c| c.doc) {
        let line = ex.line(c.start);
        let parsed = comment::parse(&c.body(), line, c.split(ex.cfg.javadoc_autobrief));
        ex.facts.errors.extend(parsed.errors);
        ex.facts.warnings.extend(parsed.warnings);
        let mut order: Vec<(u8, usize)> = ex
            .spans
            .iter()
            .filter(|e| {
                let body = match e.what {
                    What::Compound(_) => true,
                    What::Member(i) => ex.facts.members[i].kind == MemberKind::Enum,
                    _ => false,
                };
                body && e.start < c.start && c.start < e.end
            })
            .map(|e| (1, e.start))
            .collect();
        order.sort_unstable();
        order.push((0, c.start));
        // Text inside @cond is not documentation.
        let mut shown = Vec::new();
        for e in &parsed.entries {
            match e {
                Entry::Cond => hidden += 1,
                Entry::EndCond => hidden = (hidden - 1).max(0),
                _ => {}
            }
            shown.push(hidden == 0);
        }
        out.push((order, c.start, parsed.entries, shown));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out.into_iter()
        .map(|(_, at, mut entries, shown)| {
            for (e, shown) in entries.iter_mut().zip(shown) {
                if let Entry::Docs { docs, .. } = e
                    && shown
                {
                    number_xrefs(&mut docs.brief, &mut ex.facts.xref_counts);
                    number_xrefs(&mut docs.detail, &mut ex.facts.xref_counts);
                }
            }
            (at, entries)
        })
        .collect()
}

/// Give each documentation comment to the declaration it documents, and track
/// `@{ … @}`, `@name` and `@cond` ranges.
fn attach(ex: &mut Ex, comments: Vec<comment::Comment>) {
    let mut by_start = ex.spans.clone();
    // At equal starts the outer entity (larger extent) gets the comment.
    by_start.sort_by_key(|e| (e.start, std::cmp::Reverse(e.end)));
    let mut by_end = ex.spans.clone();
    by_end.sort_by_key(|e| (e.end, e.start));

    enum Open {
        Group(String),
        Members(usize),
    }
    let mut stack: Vec<Open> = Vec::new();
    // Closing a nested `@{` does not return to the outer `@name` section.
    let mut section: Option<usize> = None;
    let mut pending_name: Option<usize> = None;
    let mut cond: Option<usize> = None;
    let mut cond_depth = 0;
    // (from offset, group, member group)
    let mut regions: Vec<(usize, Option<String>, Option<usize>)> = vec![(0, None, None)];
    let mut hidden: Vec<(usize, usize)> = Vec::new();
    let mut attached: Vec<Attached> = Vec::new();
    // Group whose block ended just before this comment: `@{` may come later.
    let mut previous: Option<(usize, String)> = None;

    // A struct starts outside any `@name` section, and leaving it returns to the
    // section around it.
    enum Event<'c> {
        Enter,
        Leave,
        Comment(&'c comment::Comment),
    }
    let mut events: Vec<(usize, Event)> = Vec::new();
    for e in ex
        .spans
        .iter()
        .filter(|e| matches!(e.what, What::Compound(_)))
    {
        events.push((e.start + 1, Event::Enter));
        events.push((e.end, Event::Leave));
    }
    events.extend(
        comments
            .iter()
            .filter(|c| c.doc)
            .map(|c| (c.start, Event::Comment(c))),
    );
    events.sort_by_key(|e| e.0);
    let mut around: Vec<Option<usize>> = Vec::new();

    let mut parsed = parse_comments(ex, &comments);
    for (at, event) in events {
        let c = match event {
            Event::Comment(c) => c,
            Event::Enter | Event::Leave => {
                if matches!(event, Event::Enter) {
                    around.push(section.take());
                } else {
                    section = around.pop().flatten();
                }
                let group = regions.last().and_then(|r| r.1.clone());
                regions.push((at, group, section));
                continue;
            }
        };
        let line = ex.line(c.start);
        let mut last_group: Option<String> = None;
        let before = previous
            .take()
            .filter(|(end, _)| ex.src[*end..c.start].trim().is_empty())
            .map(|(_, g)| g);
        for e in parsed.remove(&c.start).unwrap_or_default() {
            match e {
                Entry::Cond => {
                    cond_depth += 1;
                    cond.get_or_insert(c.end);
                }
                Entry::EndCond => {
                    cond_depth -= 1;
                    if cond_depth <= 0 {
                        cond_depth = 0;
                        if let Some(s) = cond.take() {
                            hidden.push((s, c.start));
                        }
                    }
                }
                _ if cond.is_some() => {}
                Entry::Open => {
                    let group = last_group.take();
                    let named = pending_name.take();
                    let before = before
                        .clone()
                        .filter(|_| group.is_none() && named.is_none());
                    stack.push(match (group.or(before), named) {
                        (Some(g), _) => Open::Group(g),
                        (None, Some(i)) => Open::Members(i),
                        (None, None) => {
                            // Without @name this is a section without a header.
                            ex.facts.member_groups.push(MemberGroup {
                                header: String::new(),
                                body: Vec::new(),
                            });
                            Open::Members(ex.facts.member_groups.len() - 1)
                        }
                    });
                    if let Some(Open::Members(i)) = stack.last() {
                        section = Some(*i);
                    }
                }
                Entry::Close => match stack.pop() {
                    Some(Open::Members(_)) => section = None,
                    Some(Open::Group(_)) => {}
                    None => ex
                        .facts
                        .warnings
                        .push((line, "`@}` without a matching `@{`".into())),
                },
                Entry::Docs {
                    target,
                    docs,
                    text,
                    split,
                } => match target {
                    Target::Next if c.trailing => {
                        // The nearest declaration that ends before the comment.
                        let i = by_end.partition_point(|x| x.end <= c.start);
                        if let Some(e) = by_end[..i].last() {
                            attached.push(Attached {
                                what: e.what,
                                docs,
                                text,
                                split,
                                line,
                            });
                        } else if !docs.is_empty() {
                            ex.facts
                                .warnings
                                .push((line, "`<` comment follows no declaration".into()));
                        }
                    }
                    Target::Next => {
                        let i = by_start.partition_point(|x| x.start < c.end);
                        if let Some(e) = by_start.get(i) {
                            // A `}` in between closes the scope the comment is in.
                            if !closes_scope(&ex.src[c.end..e.start]) {
                                attached.push(Attached {
                                    what: e.what,
                                    docs,
                                    text,
                                    split,
                                    line,
                                });
                            }
                        }
                    }
                    Target::File(name) => ex.facts.file_docs.push(FileDoc { name, docs }),
                    Target::Group {
                        name,
                        title,
                        defines,
                    } => {
                        let parent = stack.iter().rev().find_map(|o| match o {
                            Open::Group(g) => Some(g.clone()),
                            _ => None,
                        });
                        last_group = Some(name.clone());
                        ex.facts.groups.push(GroupDef {
                            parent: parent.filter(|p| *p != name),
                            name,
                            title,
                            docs,
                            defines,
                        });
                    }
                    Target::MemberGroup(header) => {
                        // Without `@{` it lasts until the next one.
                        pending_name = Some(ex.facts.member_groups.len());
                        section = pending_name;
                        let mut body = docs.brief;
                        body.extend(docs.detail);
                        ex.facts.member_groups.push(MemberGroup { header, body });
                    }
                },
            }
            let group = stack.iter().rev().find_map(|o| match o {
                Open::Group(g) => Some(g.clone()),
                _ => None,
            });
            regions.push((c.end, group, section));
        }
        previous = last_group.map(|g| (c.end, g));
    }
    if let Some(s) = cond {
        hidden.push((s, usize::MAX));
    }
    if !stack.is_empty() {
        ex.facts
            .warnings
            .push((ex.line_starts.len(), "`@{` is never closed".into()));
    }

    // `typedef struct tag { … } name;` declares two symbols at one place, and the
    // comment in front describes both. The same goes for a tagged enum.
    let mut shared = Vec::new();
    for d in &attached {
        let type_ = match d.what {
            What::Compound(_) => true,
            What::Member(i) => ex.facts.members[i].kind == MemberKind::Enum,
            _ => false,
        };
        if type_ && let Some(of) = ex.spans.iter().find(|e| e.what == d.what) {
            for e in &ex.spans {
                if let What::Member(k) = e.what
                    && ex.facts.members[k].kind == MemberKind::Typedef
                    && (e.start, e.end) == (of.start, of.end)
                {
                    shared.push(Attached {
                        what: e.what,
                        ..d.clone()
                    });
                }
            }
        }
    }
    attached.extend(shared);
    let mut merged: Vec<Attached> = Vec::new();
    let mut index: std::collections::HashMap<What, usize> = std::collections::HashMap::new();
    for d in attached {
        if let Some(&i) = index.get(&d.what) {
            merged[i].append(d);
        } else {
            index.insert(d.what, merged.len());
            merged.push(d);
        }
    }
    for d in merged {
        let mut docs = d.docs;
        let slot = match d.what {
            What::Member(i) => &mut ex.facts.members[i].docs,
            What::Value(i, k) => &mut ex.facts.members[i].values[k].docs,
            What::Compound(i) => &mut ex.facts.compounds[i].docs,
            What::Param(i, k) => {
                // Doxygen prints these for functions only.
                if let Some(p) = ex
                    .facts
                    .members
                    .get_mut(i)
                    .and_then(|m| m.params.get_mut(k))
                {
                    let base = crate::doc::min_indent(&d.text);
                    p.docs = crate::doc::parse(&d.text, d.line, d.line, base).paras;
                }
                continue;
            }
        };
        comment::punctuate(&mut docs.brief);
        *slot = docs;
    }
    for d in &mut ex.facts.file_docs {
        comment::punctuate(&mut d.docs.brief);
    }

    let mut drop_members = Vec::new();
    let mut drop_compounds = Vec::new();
    for e in &ex.spans {
        let k = regions.partition_point(|r| r.0 <= e.start);
        let (_, group, mg) = &regions[k.saturating_sub(1)];
        let gone = hidden.iter().any(|(a, b)| e.start >= *a && e.start < *b);
        match e.what {
            What::Member(i) if ex.facts.members[i].scope.is_none() => {
                ex.facts.members[i].group.clone_from(group);
                ex.facts.members[i].member_group = *mg;
                if gone {
                    drop_members.push(i);
                }
            }
            What::Member(i) => {
                ex.facts.members[i].member_group = *mg;
                if gone {
                    drop_members.push(i);
                }
            }
            What::Compound(i) => {
                ex.facts.compounds[i].group.clone_from(group);
                if gone {
                    drop_compounds.push(i);
                }
            }
            What::Value(..) | What::Param(..) => {}
        }
    }
    remove_hidden(&mut ex.facts, &drop_members, &drop_compounds);
}

fn each_xref(paras: &mut [Para], f: &mut dyn FnMut(&str, &mut usize)) {
    for n in paras.iter_mut().flatten() {
        match n {
            Node::Xref { key, seq, body } => {
                f(key, seq);
                each_xref(body, f);
            }
            Node::Sect { seq, body, .. } => {
                f(crate::world::HEADINGS, seq);
                each_xref(body, f);
            }
            Node::Section { body, .. } | Node::Quote(body) => each_xref(body, f),
            Node::List { items, .. } => items.iter_mut().for_each(|i| each_xref(i, f)),
            Node::Params { items, .. } => items.iter_mut().for_each(|i| each_xref(&mut i.body, f)),
            _ => {}
        }
    }
}

fn number_xrefs(paras: &mut [Para], counts: &mut std::collections::BTreeMap<String, usize>) {
    each_xref(paras, &mut |key, seq| {
        let c = counts.entry(key.to_string()).or_default();
        *c += 1;
        *seq = *c;
    });
}

fn xref_numbers(paras: &[Para], out: &mut Vec<usize>) {
    each_xref(&mut paras.to_vec(), &mut |_, seq| out.push(*seq));
}

fn set_xref_numbers(paras: &mut [Para], from: &mut dyn Iterator<Item = usize>) {
    each_xref(paras, &mut |_, seq| *seq = from.next().unwrap_or(0));
}

/// Whether `}` in the gap closes a scope opened before it.
fn closes_scope(gap: &str) -> bool {
    let mut depth = 0i32;
    for b in gap.bytes() {
        match b {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// A second comment on the same entity: its brief joins the details.
pub fn merge_docs(into: &mut Docs, d: Docs) {
    if into.is_empty() {
        let mut g = std::mem::take(&mut into.ingroups);
        *into = d;
        g.extend(std::mem::take(&mut into.ingroups));
        into.ingroups = g;
        return;
    }
    if into.brief.is_empty() {
        into.brief = d.brief;
    } else {
        into.detail.extend(d.brief);
    }
    into.detail.extend(d.detail);
    into.ingroups.extend(d.ingroups);
}

fn remove_hidden(f: &mut FileFacts, members: &[usize], compounds: &[usize]) {
    if members.is_empty() && compounds.is_empty() {
        return;
    }
    let mut keep = Vec::new();
    let mut map = vec![None; f.compounds.len()];
    for (i, c) in std::mem::take(&mut f.compounds).into_iter().enumerate() {
        let parent_gone = c.parent.is_some_and(|p| map[p].is_none());
        if !compounds.contains(&i) && !parent_gone {
            map[i] = Some(keep.len());
            keep.push(Compound {
                parent: c.parent.and_then(|p| map[p]),
                ..c
            });
        }
    }
    f.compounds = keep;
    f.members = std::mem::take(&mut f.members)
        .into_iter()
        .enumerate()
        .filter(|(i, m)| !members.contains(i) && m.scope.is_none_or(|s| map[s].is_some()))
        .map(|(_, mut m)| {
            m.scope = m.scope.and_then(|s| map[s]);
            m
        })
        .collect();
}
