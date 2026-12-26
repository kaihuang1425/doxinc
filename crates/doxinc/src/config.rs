//! Doxyfile reader.
//!
//! Every key is checked against Doxygen's own option list. A setting is
//! accepted only if doxinc implements it, it cannot affect XML output, or it
//! equals Doxygen's default. Anything else is refused with file and line.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};

const DEFAULTS: &str = include_str!("doxyfile_defaults.txt");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    pub file: String,
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for Diag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Line 0: the fault is that something is missing.
        if self.line == 0 {
            return write!(f, "{}: error: {}", self.file, self.msg);
        }
        write!(f, "{}:{}: error: {}", self.file, self.line, self.msg)
    }
}

#[derive(Debug, Clone, Default)]
struct Setting {
    values: Vec<String>,
    line: usize,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub base: PathBuf,
    pub input: Vec<String>,
    pub file_patterns: Vec<String>,
    pub recursive: bool,
    pub exclude: Vec<String>,
    pub include_path: Vec<String>,
    pub predefined: Vec<String>,
    pub macro_expansion: bool,
    pub expand_only_predef: bool,
    pub extract_all: bool,
    pub extract_static: bool,
    pub javadoc_autobrief: bool,
    pub strip_from_path: Vec<String>,
    pub output_directory: String,
    pub xml_output: String,
    pub threads: usize,
    /// One entry per effective setting, so a change can be named.
    pub effective: BTreeMap<String, String>,
}

/// Settings doxinc reads.
const HANDLED: &[&str] = &[
    "INPUT",
    "FILE_PATTERNS",
    "RECURSIVE",
    "EXCLUDE",
    "INCLUDE_PATH",
    "PREDEFINED",
    "MACRO_EXPANSION",
    "EXPAND_ONLY_PREDEF",
    "EXTRACT_ALL",
    "EXTRACT_STATIC",
    "JAVADOC_AUTOBRIEF",
    "OPTIMIZE_OUTPUT_FOR_C",
    "STRIP_FROM_PATH",
    "OUTPUT_DIRECTORY",
    "XML_OUTPUT",
    "GENERATE_XML",
    "GENERATE_HTML",
    "GENERATE_LATEX",
    "XML_PROGRAMLISTING",
    "NUM_PROC_THREADS",
    "QUIET",
    "PROJECT_NAME",
];

/// Settings that only affect other generators, diagnostics or branding.
const INERT_PREFIXES: &[&str] = &[
    "HTML_",
    "LATEX_",
    "RTF_",
    "MAN_",
    "DOCBOOK_",
    "DOCSET_",
    "CHM_",
    "QHP_",
    "QCH_",
    "QHG_",
    "ECLIPSE_",
    "PLANTUML_",
    "MERMAID_",
    "PERLMOD_",
    "SQLITE3_",
    "WARN_",
    "MATHJAX_",
    "TREEVIEW_",
    "PROJECT_",
    "SEARCHENGINE",
    "SEARCHDATA_",
    "EXTERNAL_SEARCH",
    "EXTRA_SEARCH_",
];
const INERT: &[&str] = &[
    "DOXYFILE_ENCODING",
    "WARNINGS",
    "GENERATE_TREEVIEW",
    "FULL_SIDEBAR",
    "DISABLE_INDEX",
    "COMPACT_LATEX",
    "COMPACT_RTF",
    "PAPER_TYPE",
    "EXTRA_PACKAGES",
    "PDF_HYPERLINKS",
    "USE_PDFLATEX",
    "HHC_LOCATION",
    "BINARY_TOC",
    "TOC_EXPAND",
    "SERVER_BASED_SEARCH",
    "ENUM_VALUES_PER_LINE",
    "SHOW_ENUM_VALUES",
    "EXT_LINKS_IN_WINDOW",
    "OBFUSCATE_EMAILS",
    "FORMULA_FONTSIZE",
    "FORMULA_MACROFILE",
    "USE_MATHJAX",
    "DISABLE_ADSENSE",
    "TIMESTAMP",
];

fn defaults() -> HashMap<&'static str, &'static str> {
    DEFAULTS
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .collect()
}

fn split_values(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\\' if it.peek() == Some(&'"') => {
                cur.push('"');
                any = true;
                it.next();
            }
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if !quoted && (c.is_whitespace() || c == ',') => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Cut a `#` comment, honouring quotes. As in Doxygen, `#` inside a word is kept.
fn strip_comment(s: &str) -> &str {
    let mut quoted = false;
    let mut prev_ws = true;
    for (i, c) in s.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '#' if !quoted && prev_ws => return &s[..i],
            _ => {}
        }
        prev_ws = c.is_whitespace();
    }
    s
}

type Settings = BTreeMap<String, Setting>;

fn read_settings(text: &str, file: &str) -> Result<Settings, Vec<Diag>> {
    let known = defaults();
    let mut settings: Settings = BTreeMap::new();
    let mut errs = Vec::new();
    let err = |line: usize, msg: String| Diag {
        file: file.to_string(),
        line,
        msg,
    };
    let lines: Vec<&str> = text.trim_start_matches('\u{feff}').lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let start = i + 1;
        let first = strip_comment(lines[i]).trim();
        i += 1;
        if first.is_empty() {
            continue;
        }
        let mut logical = first.to_string();
        while logical.ends_with('\\') {
            logical.pop();
            logical.push(' ');
            let Some(next) = lines.get(i) else {
                errs.push(err(start, "line continuation at end of file".into()));
                break;
            };
            i += 1;
            // A comment line inside a continued list is skipped, not a terminator.
            if next.trim_start().starts_with('#') {
                logical.push('\\');
                continue;
            }
            let part = strip_comment(next).trim();
            if part.is_empty() {
                errs.push(err(
                    i,
                    "line continuation is followed by an empty line".into(),
                ));
                break;
            }
            if let Some(key) = part
                .split('=')
                .next()
                .map(|k| k.trim_end_matches('+').trim())
                && part.contains('=')
                && known.contains_key(key)
            {
                errs.push(err(
                    i,
                    format!("`{key}` is swallowed by the setting above, whose line ends in `\\`"),
                ));
                break;
            }
            logical.push_str(part);
        }
        if logical.starts_with('@') {
            errs.push(err(
                start,
                format!(
                    "`{}` is not supported; inline the included settings",
                    logical.split_whitespace().next().unwrap_or("@")
                ),
            ));
            continue;
        }
        let Some(eq) = logical.find('=') else {
            errs.push(err(
                start,
                format!("expected `KEY = value`, found `{logical}`"),
            ));
            continue;
        };
        let append = logical[..eq].ends_with('+');
        let key = logical[..eq].trim_end_matches('+').trim().to_string();
        let raw = logical[eq + 1..].trim();
        if !known.contains_key(key.as_str()) {
            errs.push(err(
                start,
                format!("unknown option `{key}` (checked against Doxygen 1.18.0)"),
            ));
            continue;
        }
        if raw.contains("$(") {
            errs.push(err(
                start,
                format!("environment expansion in `{key}` is not supported"),
            ));
            continue;
        }
        let values = split_values(raw);
        let entry = settings.entry(key).or_default();
        if append {
            entry.values.extend(values);
        } else {
            entry.values = values;
        }
        entry.line = start;
    }
    if errs.is_empty() {
        Ok(settings)
    } else {
        Err(errs)
    }
}

fn is_inert(key: &str) -> bool {
    INERT.contains(&key) || INERT_PREFIXES.iter().any(|p| key.starts_with(p))
}

impl Config {
    pub fn load(path: &Path, base: &Path) -> Result<Config, Vec<Diag>> {
        let shown = path.to_string_lossy().replace('\\', "/");
        let bytes = std::fs::read(path).map_err(|e| {
            vec![Diag {
                file: shown.clone(),
                line: 0,
                msg: format!("cannot read Doxyfile: {e}"),
            }]
        })?;
        let text = String::from_utf8(bytes).map_err(|_| {
            vec![Diag {
                file: shown.clone(),
                line: 0,
                msg: "Doxyfile is not valid UTF-8".into(),
            }]
        })?;
        Config::parse(&text, &shown, base)
    }

    pub fn parse(text: &str, file: &str, base: &Path) -> Result<Config, Vec<Diag>> {
        let settings = read_settings(text, file)?;
        let known = defaults();
        let mut errs = Vec::new();
        let line_of = |k: &str| settings.get(k).map_or(0, |s| s.line);
        let mut fail = |k: &str, msg: String| {
            errs.push(Diag {
                file: file.to_string(),
                line: line_of(k),
                msg,
            });
        };

        for (key, s) in &settings {
            if HANDLED.contains(&key.as_str()) || is_inert(key) {
                continue;
            }
            // An empty scalar means "default" to Doxygen.
            let default = split_values(known[key.as_str()]);
            let same = s.values.len() == default.len()
                && s.values
                    .iter()
                    .zip(&default)
                    .all(|(a, b)| a.eq_ignore_ascii_case(b));
            if !same && !s.values.is_empty() {
                let hint = if key.contains("FILTER") {
                    "; filters are never executed"
                } else {
                    ""
                };
                fail(
                    key,
                    format!(
                        "unsupported output-affecting option `{key} = {}`{hint}",
                        s.values.join(" ")
                    ),
                );
            }
        }

        let list = |k: &str| -> Vec<String> {
            settings.get(k).map_or_else(
                || split_values(known[k]),
                |s| s.values.iter().filter(|v| !v.is_empty()).cloned().collect(),
            )
        };
        let mut flag = |k: &str| -> bool {
            let v = settings
                .get(k)
                .and_then(|s| s.values.first().cloned())
                .unwrap_or_else(|| known[k].to_string());
            match v.to_ascii_uppercase().as_str() {
                "YES" | "TRUE" | "1" | "ALL" => true,
                "NO" | "FALSE" | "0" | "NONE" => false,
                _ => {
                    fail(k, format!("`{k}` must be YES or NO, found `{v}`"));
                    false
                }
            }
        };

        let generate_xml = flag("GENERATE_XML");
        let html = flag("GENERATE_HTML");
        let latex = flag("GENERATE_LATEX");
        let listing = flag("XML_PROGRAMLISTING");
        let recursive = flag("RECURSIVE");
        let macro_expansion = flag("MACRO_EXPANSION");
        let expand_only_predef = flag("EXPAND_ONLY_PREDEF");
        let extract_all = flag("EXTRACT_ALL");
        let extract_static = flag("EXTRACT_STATIC");
        let javadoc_autobrief = flag("JAVADOC_AUTOBRIEF");
        // Checked only: both are accepted with either value.
        flag("OPTIMIZE_OUTPUT_FOR_C");
        flag("QUIET");
        if !generate_xml {
            fail(
                "GENERATE_XML",
                "GENERATE_XML must be YES; doxinc only writes XML".into(),
            );
        }
        for (on, k) in [(html, "GENERATE_HTML"), (latex, "GENERATE_LATEX")] {
            if on {
                fail(
                    k,
                    format!("{k} must be NO (Doxygen's default is YES); doxinc only writes XML"),
                );
            }
        }
        if listing {
            fail(
                "XML_PROGRAMLISTING",
                "XML_PROGRAMLISTING must be NO (Doxygen's default is YES); source listings are not written"
                    .into(),
            );
        }
        let threads = list("NUM_PROC_THREADS")
            .first()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(1);
        let input = list("INPUT");
        if input.is_empty() {
            fail("INPUT", "INPUT is empty; set it explicitly".into());
        }
        for p in &input {
            if !base.join(p).exists() {
                fail("INPUT", format!("INPUT path `{p}` does not exist"));
            }
        }
        for k in ["EXCLUDE", "FILE_PATTERNS"] {
            if list(k).is_empty() && k == "FILE_PATTERNS" {
                fail(k, "FILE_PATTERNS is empty".into());
            }
        }
        let output_directory = list("OUTPUT_DIRECTORY")
            .first()
            .cloned()
            .unwrap_or_default();
        let xml_output = list("XML_OUTPUT")
            .first()
            .cloned()
            .unwrap_or_else(|| "xml".into());
        if !errs.is_empty() {
            errs.sort_by_key(|d| d.line);
            return Err(errs);
        }

        let mut effective = BTreeMap::new();
        for k in HANDLED {
            if ["NUM_PROC_THREADS", "QUIET", "PROJECT_NAME"].contains(k) {
                continue;
            }
            effective.insert((*k).to_string(), list(k).join("\u{1f}"));
        }
        Ok(Config {
            base: base.to_path_buf(),
            input,
            file_patterns: list("FILE_PATTERNS"),
            recursive,
            exclude: list("EXCLUDE"),
            include_path: list("INCLUDE_PATH"),
            predefined: list("PREDEFINED"),
            macro_expansion,
            expand_only_predef,
            extract_all,
            extract_static,
            javadoc_autobrief,
            strip_from_path: list("STRIP_FROM_PATH"),
            output_directory,
            xml_output,
            threads,
            effective,
        })
    }

    pub fn output_root(&self) -> PathBuf {
        self.base.join(&self.output_directory)
    }

    pub fn xml_dir(&self) -> PathBuf {
        self.output_root().join(&self.xml_output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: &str = "INPUT = .\nGENERATE_XML = YES\nGENERATE_HTML = NO\nGENERATE_LATEX = NO\nXML_PROGRAMLISTING = NO\n";

    fn parse(extra: &str) -> Result<Config, Vec<Diag>> {
        Config::parse(&format!("{MIN}{extra}"), "Doxyfile", Path::new("."))
    }

    #[test]
    fn continuation_append_quotes_and_comments() {
        let c = parse(
            "PREDEFINED = A=1 \\\n  \"F(x)=x y\" \\\n# note\n  B # tail\nPREDEFINED += \"C=\\\"s\\\"\"\n",
        )
        .unwrap();
        assert_eq!(c.predefined, ["A=1", "F(x)=x y", "B", "C=\"s\""]);
    }

    #[test]
    fn refuses_filters_with_line() {
        let e = parse("INPUT_FILTER = \"sed s/a/b/\"\n").unwrap_err();
        assert_eq!(e.len(), 1);
        assert_eq!(e[0].line, 6);
        assert!(e[0].msg.contains("never executed"), "{}", e[0]);
    }

    #[test]
    fn refuses_unknown_env_and_include() {
        assert!(
            parse("NOT_AN_OPTION = 1\n").unwrap_err()[0]
                .msg
                .contains("unknown option")
        );
        assert!(
            parse("EXCLUDE = $(HOME)/x\n").unwrap_err()[0]
                .msg
                .contains("environment")
        );
        assert!(
            parse("@INCLUDE = other\n").unwrap_err()[0]
                .msg
                .contains("@INCLUDE")
        );
    }

    #[test]
    fn accepts_defaults_and_inert_settings() {
        assert!(parse("HTML_COLORSTYLE_HUE = 10\nTAB_SIZE = 4\nMARKDOWN_SUPPORT = YES\n").is_ok());
        assert!(parse("MARKDOWN_SUPPORT = NO\n").is_err());
        assert!(parse("TAB_SIZE = 8\n").is_err());
    }

    #[test]
    fn html_must_be_switched_off() {
        let e = Config::parse("INPUT = .\nGENERATE_XML = YES\n", "D", Path::new(".")).unwrap_err();
        assert_eq!(e.len(), 3);
    }

    #[test]
    fn dangling_continuation_is_an_error() {
        assert!(parse("EXCLUDE = a \\\n").is_err());
        let e = parse("EXCLUDE = a \\\nRECURSIVE = YES\n").unwrap_err();
        assert!(e[0].msg.contains("RECURSIVE") && e[0].line > 1, "{e:?}");
    }
}
