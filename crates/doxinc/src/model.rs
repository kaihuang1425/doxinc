//! Facts extracted from one file. They depend only on that file, the directives
//! of what it includes, and the configuration, so they can be cached per file.
//! Names are resolved later, against the symbols of every file.

use crate::preproc::Include;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MemberKind {
    Define,
    Enum,
    Typedef,
    Variable,
    Function,
}

impl MemberKind {
    pub fn xml(self) -> &'static str {
        match self {
            MemberKind::Define => "define",
            MemberKind::Enum => "enum",
            MemberKind::Typedef => "typedef",
            MemberKind::Variable => "variable",
            MemberKind::Function => "function",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CompoundKind {
    Struct,
    Union,
}

impl CompoundKind {
    pub fn xml(self) -> &'static str {
        match self {
            CompoundKind::Struct => "struct",
            CompoundKind::Union => "union",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Style {
    Bold,
    Emphasis,
    Code,
    Strike,
    Sub,
    Sup,
    Underline,
    Small,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ParamDoc {
    /// Name and optional direction ("in", "out" or "inout").
    pub names: Vec<(String, Option<String>)>,
    pub body: Vec<Para>,
}

pub type Para = Vec<Node>;

/// Documentation tree. `Word` is a token that may become a link.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Node {
    Text(String),
    Word {
        text: String,
        /// In `@see` and code spans every symbol links; elsewhere bare words
        /// link only to types.
        any: bool,
    },
    Styled(Style, Vec<Node>),
    Url(String, Vec<Node>),
    Ref {
        target: String,
        text: Option<Vec<Node>>,
        line: usize,
    },
    Break,
    Ndash,
    Mdash,
    Rule,
    List {
        ordered: bool,
        items: Vec<Vec<Para>>,
    },
    Params {
        kind: String,
        items: Vec<ParamDoc>,
    },
    Section {
        kind: String,
        title: Option<String>,
        body: Vec<Para>,
    },
    /// `@deprecated`, `@todo`, `@bug`, `@test`: an entry on a collected page.
    Xref {
        key: String,
        /// Position among this file's entries for the key, from 1.
        seq: usize,
        body: Vec<Para>,
    },
    /// A Markdown heading with the text below it. Doxygen numbers headings
    /// through the whole project; `seq` counts them within the file.
    Sect {
        level: usize,
        seq: usize,
        title: Vec<Node>,
        body: Vec<Para>,
    },
    Code {
        text: String,
        /// File extension that selects the highlighter, such as `.c`.
        lang: Option<String>,
    },
    Verbatim(String),
    Quote(Vec<Para>),
    Anchor(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Docs {
    pub brief: Vec<Para>,
    pub detail: Vec<Para>,
    pub ingroups: Vec<String>,
}

impl Docs {
    pub fn is_empty(&self) -> bool {
        self.brief.is_empty() && self.detail.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Param {
    pub ty: String,
    pub name: Option<String>,
    pub array: Option<String>,
    /// Text of a `/**<` comment next to the parameter.
    pub docs: Vec<Para>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Loc {
    pub line: usize,
    pub col: usize,
    /// First and last body line; the last is -1 for one-line entities.
    pub body: Option<(usize, i64)>,
    pub declaration: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct EnumValue {
    pub name: String,
    pub init: Option<String>,
    pub docs: Docs,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Member {
    pub kind: MemberKind,
    pub name: String,
    pub ty: String,
    /// Doxygen's `definition` text. Member ids hash this.
    pub definition: String,
    pub args: String,
    pub params: Vec<Param>,
    pub init: Option<String>,
    pub bitfield: Option<String>,
    pub is_static: bool,
    pub is_extern: bool,
    pub is_inline: bool,
    pub values: Vec<EnumValue>,
    pub docs: Docs,
    pub loc: Loc,
    /// Index into `FileFacts::compounds` for struct and union members.
    pub scope: Option<usize>,
    /// Group opened with `@{` around this declaration.
    pub group: Option<String>,
    /// Index into `FileFacts::member_groups`.
    pub member_group: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Compound {
    pub kind: CompoundKind,
    /// Name used in ids and definitions, e.g. `outer::@123` for an anonymous type.
    pub name: String,
    /// Name Doxygen displays, e.g. `outer::[struct].inner`.
    pub shown: String,
    pub parent: Option<usize>,
    pub docs: Docs,
    pub loc: Loc,
    pub group: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GroupDef {
    pub name: String,
    pub title: Option<String>,
    pub docs: Docs,
    /// Group whose `@{` encloses this definition.
    pub parent: Option<String>,
    /// `@addtogroup` and `@ingroup` do not claim the title.
    pub defines: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MemberGroup {
    pub header: String,
    pub body: Vec<Para>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileDoc {
    /// Name given to `@file`; empty for the file itself.
    pub name: String,
    pub docs: Docs,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileFacts {
    pub shown: String,
    pub includes: Vec<Include>,
    pub members: Vec<Member>,
    pub compounds: Vec<Compound>,
    pub groups: Vec<GroupDef>,
    pub member_groups: Vec<MemberGroup>,
    pub file_docs: Vec<FileDoc>,
    /// Number of `@deprecated`, `@todo`, `@bug` and `@test` entries.
    pub xref_counts: BTreeMap<String, usize>,
    /// Problems that stop publication, with line numbers.
    pub errors: Vec<(usize, String)>,
    pub warnings: Vec<(usize, String)>,
}
