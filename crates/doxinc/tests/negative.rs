//! Every fixture in `fixtures/negative` must be refused or warned about, with a
//! file and line, and a refused run must not publish anything.

mod common;
use common::*;
use std::fs;

/// Text that the message must contain for each kind of refusal.
fn message(kind: &str) -> &'static str {
    match kind {
        "unsupported-option" | "unknown-option" => "",
        "config-syntax" => "Doxyfile:",
        "missing-input" => "does not exist",
        "encoding" => "not valid UTF-8",
        "syntax" => "error:",
        other => panic!("no message known for `{other}`"),
    }
}

#[test]
fn every_negative_fixture_is_refused_or_reported() {
    let mut seen = 0;
    for e in fs::read_dir(fixtures().join("negative")).unwrap() {
        let from = e.unwrap().path();
        if !from.is_dir() {
            continue;
        }
        seen += 1;
        let name = from.file_name().unwrap().to_string_lossy().into_owned();
        let dir = temp("negative");
        copy(&from, &dir);
        let expect = fs::read_to_string(dir.join("EXPECT")).unwrap();
        let (verdict, rest) = expect.trim().split_once(": ").unwrap();
        let mut words = rest.split_whitespace();
        let kind = words.next().unwrap();
        let detail = words.next().unwrap_or("");
        let o = doxinc(&dir, &["Doxyfile"]);
        let text =
            String::from_utf8_lossy(&o.stderr).into_owned() + &String::from_utf8_lossy(&o.stdout);
        assert!(
            text.contains(detail),
            "{name}: `{detail}` is not named in: {text}"
        );
        if verdict == "warn" {
            assert!(o.status.success(), "{name}: {text}");
            assert!(text.contains("warning:"), "{name}: {text}");
        } else {
            let code = o.status.code();
            assert!(matches!(code, Some(1 | 2)), "{name}: exit {code:?}: {text}");
            assert!(text.contains(message(kind)), "{name}: {text}");
            let line = text.lines().any(|l| {
                l.split(':')
                    .any(|p| p.parse::<usize>().is_ok_and(|n| n > 0))
            });
            assert!(
                line || kind == "encoding",
                "{name}: no line number in: {text}"
            );
            for out in ["build/xml", "out/xml", "xml"] {
                assert!(
                    xml(&dir.join(out)).is_empty(),
                    "{name}: published after refusing"
                );
            }
        }
    }
    assert_eq!(seen, 10);
}

/// A refusal in the middle of work leaves the last good output alone.
#[test]
fn a_broken_edit_keeps_the_published_files() {
    let dir = temp("keep");
    copy(&fixtures().join("c99lib"), &dir);
    ok(&dir, &["Doxyfile"]);
    let before = xml(&dir.join("build/xml"));
    let h = dir.join("include/rl_core.h");
    let good = fs::read_to_string(&h).unwrap();
    fs::write(&h, good.replace("struct", "struct {")).unwrap();
    assert_eq!(doxinc(&dir, &["Doxyfile"]).status.code(), Some(2));
    assert_same(&before, &xml(&dir.join("build/xml")), "after a refused run");
    fs::write(&h, good).unwrap();
    assert!(ok(&dir, &["Doxyfile"]).contains("unchanged"));
}
