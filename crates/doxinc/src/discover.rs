//! Input discovery: INPUT, FILE_PATTERNS, RECURSIVE and EXCLUDE.

use crate::config::{Config, Diag};
use std::path::{Component, Path, PathBuf};

/// Lexically normalise `.` and `..` and use forward slashes.
pub fn norm(p: &Path) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut prefix = String::new();
    for c in p.components() {
        match c {
            Component::Prefix(x) => prefix.push_str(&x.as_os_str().to_string_lossy()),
            Component::RootDir => prefix.push('/'),
            Component::CurDir => {}
            Component::ParentDir => {
                if out.last().is_some_and(|l| l != "..") {
                    out.pop();
                } else {
                    out.push("..".into());
                }
            }
            Component::Normal(s) => out.push(s.to_string_lossy().into_owned()),
        }
    }
    format!("{}{}", prefix.replace('\\', "/"), out.join("/"))
}

/// `*` and `?` matching, case-insensitive on Windows as in Doxygen.
pub fn wildcard(pat: &str, name: &str) -> bool {
    fn go(p: &[char], n: &[char]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some(('*', rest)) => (0..=n.len()).any(|i| go(rest, &n[i..])),
            Some(('?', rest)) => !n.is_empty() && go(rest, &n[1..]),
            Some((c, rest)) => n.first() == Some(c) && go(rest, &n[1..]),
        }
    }
    let fold = |s: &str| -> Vec<char> {
        if cfg!(windows) {
            s.to_lowercase().chars().collect()
        } else {
            s.chars().collect()
        }
    };
    go(&fold(pat), &fold(name))
}

const C_EXT: &[&str] = &["h", "c", "hh", "hpp", "hxx", "h++", "inc"];

pub struct Input {
    pub abs: PathBuf,
    /// Path as Doxygen shows it: with STRIP_FROM_PATH or the working directory removed.
    pub shown: String,
}

pub fn shown_path(cfg: &Config, abs: &str) -> String {
    let base = norm(&cfg.base);
    let mut prefixes: Vec<String> = cfg
        .strip_from_path
        .iter()
        .map(|p| norm(&cfg.base.join(p)))
        .collect();
    if prefixes.is_empty() {
        prefixes.push(base);
    }
    let best = prefixes
        .iter()
        .filter_map(|p| {
            let head = abs.get(..p.len())?;
            let same = if cfg!(windows) {
                head.eq_ignore_ascii_case(p)
            } else {
                head == p
            };
            (same && abs[p.len()..].starts_with('/')).then_some(p.len() + 1)
        })
        .max();
    best.map_or_else(|| abs.to_string(), |n| abs[n..].to_string())
}

fn walk(
    dir: &Path,
    cfg: &Config,
    excluded: &dyn Fn(&str) -> bool,
    out: &mut Vec<String>,
) -> std::io::Result<()> {
    for e in std::fs::read_dir(dir)? {
        let e = e?;
        let path = e.path();
        let shown = norm(&path);
        if excluded(&shown) {
            continue;
        }
        let name = e.file_name().to_string_lossy().into_owned();
        let ty = std::fs::metadata(&path)?;
        if ty.is_dir() {
            // As in Doxygen, hidden directories are not entered.
            if cfg.recursive && !name.starts_with('.') {
                walk(&path, cfg, excluded, out)?;
            }
        } else if cfg.file_patterns.iter().any(|p| wildcard(p, &name)) {
            out.push(shown);
        }
    }
    Ok(())
}

pub fn inputs(cfg: &Config) -> Result<Vec<Input>, Diag> {
    let fail = |file: &str, msg: String| Diag {
        file: file.to_string(),
        line: 0,
        msg,
    };
    let fold = |s: &str| {
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s.to_string()
        }
    };
    let excl: Vec<String> = cfg
        .exclude
        .iter()
        .map(|p| fold(&norm(&cfg.base.join(p))))
        .collect();
    let excluded = |p: &str| {
        let p = fold(p);
        excl.iter().any(|e| {
            p == *e
                || p.strip_prefix(e.as_str())
                    .is_some_and(|r| r.starts_with('/'))
        })
    };
    let mut files = Vec::new();
    for p in &cfg.input {
        let abs = cfg.base.join(p);
        let meta = std::fs::metadata(&abs).map_err(|e| fail(p, format!("INPUT path: {e}")))?;
        if meta.is_dir() {
            walk(&abs, cfg, &excluded, &mut files).map_err(|e| fail(p, format!("{e}")))?;
        } else if !excluded(&norm(&abs)) {
            files.push(norm(&abs));
        }
    }
    files.sort_by_key(|f| fold(f));
    files.dedup();
    for f in &files {
        let ext = Path::new(f)
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if !C_EXT.contains(&ext.as_str()) {
            return Err(fail(
                &shown_path(cfg, f),
                "only C sources and headers are supported; narrow FILE_PATTERNS or EXCLUDE this file"
                    .into(),
            ));
        }
    }
    Ok(files
        .into_iter()
        .map(|f| Input {
            shown: shown_path(cfg, &f),
            abs: PathBuf::from(&f),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards() {
        assert!(wildcard("*.h", "a.h"));
        assert!(!wildcard("*.h", "a.hh"));
        assert!(wildcard("a?c*", "abcdef"));
        assert!(!wildcard("?", ""));
    }

    #[test]
    fn normalises_dots() {
        assert_eq!(norm(Path::new("a/./b/../c")), "a/c");
        assert_eq!(norm(Path::new("../x")), "../x");
    }
}
