//! Interrupted runs, damaged caches, outside changes and two runs at once.

mod common;
use common::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn start() -> PathBuf {
    let dir = temp("recovery");
    copy(&fixtures().join("c99lib"), &dir);
    dir
}

fn state(dir: &Path) -> PathBuf {
    let d = dir.join("build/.doxinc");
    fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("state")
        })
        .unwrap()
}

fn rename_symbol(dir: &Path) {
    let h = dir.join("include/rl_buffer.h");
    let t = fs::read_to_string(&h).unwrap();
    fs::write(&h, t.replace("rl_buffer_push", "rl_buffer_append")).unwrap();
}

/// Stop after every possible number of writes, during an update; the next run
/// must repair the output whatever was left behind.
#[test]
fn a_run_killed_at_any_write_is_repaired() {
    let reference = start();
    rename_symbol(&reference);
    ok(&reference, &["Doxyfile"]);
    let want = xml(&reference.join("build/xml"));
    let mut crashes = 0;
    for n in 1..64 {
        let dir = start();
        ok(&dir, &["Doxyfile"]);
        rename_symbol(&dir);
        let o = Command::new(env!("CARGO_BIN_EXE_doxinc"))
            .arg("Doxyfile")
            .env("DOXINC_TEST_CRASH_AFTER", n.to_string())
            .current_dir(&dir)
            .output()
            .unwrap();
        if o.status.success() {
            break;
        }
        crashes += 1;
        // Even now every published file is complete.
        for (name, b) in xml_and_temporaries(&dir) {
            let t = String::from_utf8(b).unwrap();
            assert!(
                t.trim_end().ends_with("</doxygen>") || t.trim_end().ends_with("</doxygenindex>"),
                "{name} is cut short"
            );
        }
        ok(&dir, &["Doxyfile"]);
        assert_same(
            &want,
            &xml(&dir.join("build/xml")),
            &format!("crash after {n} writes"),
        );
        assert!(ok(&dir, &["Doxyfile"]).contains("unchanged"));
    }
    assert!(crashes >= 3, "only {crashes} crashes were simulated");
}

fn xml_and_temporaries(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fs::read_dir(dir.join("build/xml"))
        .unwrap()
        .map(|e| e.unwrap())
        .filter(|e| e.file_name().to_string_lossy().ends_with(".xml"))
        .map(|e| {
            (
                e.file_name().into_string().unwrap(),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect()
}

#[test]
fn a_damaged_cache_is_rebuilt() {
    let dir = start();
    ok(&dir, &["Doxyfile"]);
    let want = xml(&dir.join("build/xml"));
    let path = state(&dir);
    let good = fs::read(&path).unwrap();
    let mut cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("half", good[..good.len() / 2].to_vec()),
        ("noise", b"\xff\x00 not a cache".to_vec()),
    ];
    // Flip one byte at places across the whole file.
    for k in 1..12 {
        let mut b = good.clone();
        let at = b.len() * k / 12;
        b[at] ^= 0x01;
        cases.push(("flipped byte", b));
    }
    for (what, bytes) in cases {
        fs::write(&path, &bytes).unwrap();
        // An edit at the same time must not slip through either.
        let text = ok(&dir, &["--explain", "Doxyfile"]);
        assert_same(&want, &xml(&dir.join("build/xml")), what);
        assert!(
            text.contains("cache") || text.contains("state"),
            "{what} was not reported: {text}"
        );
        assert!(ok(&dir, &["Doxyfile"]).contains("unchanged"), "{what}");
    }
}

#[test]
fn outputs_changed_by_others_are_restored() {
    let dir = start();
    ok(&dir, &["Doxyfile"]);
    let out = dir.join("build/xml");
    let want = xml(&out);
    fs::write(out.join("index.xml"), "changed").unwrap();
    fs::remove_file(out.join("rl__core_8h.xml")).unwrap();
    ok(&dir, &["Doxyfile"]);
    assert_same(&want, &xml(&out), "after outside changes");
}

/// Files that doxinc did not write stay, for example those of stock Doxygen.
#[test]
fn foreign_files_are_left_alone() {
    let dir = start();
    fs::create_dir_all(dir.join("build/xml")).unwrap();
    fs::write(dir.join("build/xml/compound.xsd"), "<schema/>").unwrap();
    ok(&dir, &["Doxyfile"]);
    ok(&dir, &["--clean", "Doxyfile"]);
    assert_eq!(
        fs::read(dir.join("build/xml/compound.xsd")).unwrap(),
        b"<schema/>"
    );
}

#[test]
fn two_runs_at_once_wait_for_each_other() {
    let dir = start();
    let runs: Vec<_> = (0..6)
        .map(|_| {
            Command::new(env!("CARGO_BIN_EXE_doxinc"))
                .arg("Doxyfile")
                .current_dir(&dir)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    for mut r in runs {
        assert!(r.wait().unwrap().success());
    }
    let got = xml(&dir.join("build/xml"));
    let other = start();
    ok(&other, &["Doxyfile"]);
    assert_same(&xml(&other.join("build/xml")), &got, "concurrent runs");
}
