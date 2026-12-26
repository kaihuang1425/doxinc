//! After every edit an incremental run must equal a clean one, change the files
//! that stock Doxygen changes, and leave the rest untouched on disk.

mod common;
use common::*;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

fn scenarios() -> Vec<Value> {
    let text = fs::read_to_string(fixtures().join("edits/edits.json")).unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    v["scenarios"].as_array().unwrap().clone()
}

/// Same operations as `fixtures/edits/apply_edit.py`.
fn apply(dir: &Path, s: &Value) {
    for op in s["ops"].as_array().unwrap() {
        let get = |k: &str| op[k].as_str().unwrap();
        let path = dir.join(get("path"));
        if get("op") == "add" {
            assert!(!path.exists());
            fs::copy(fixtures().join("edits").join(get("source")), path).unwrap();
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let find = get("find");
        let count = op["count"].as_u64().unwrap_or(1) as usize;
        assert_eq!(text.matches(find).count(), count, "{find}");
        match get("op") {
            "replace" => fs::write(&path, text.replace(find, get("with"))).unwrap(),
            "delete" => fs::write(&path, text.replace(find, "")).unwrap(),
            "move" => {
                fs::write(&path, text.replace(find, "")).unwrap();
                let to = dir.join(get("to"));
                let t = fs::read_to_string(&to).unwrap();
                let before = get("before");
                assert_eq!(t.matches(before).count(), 1);
                fs::write(&to, t.replace(before, &format!("{find}{before}"))).unwrap();
            }
            other => panic!("{other}"),
        }
    }
}

fn times(dir: &Path) -> BTreeMap<String, SystemTime> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let t = e.metadata().unwrap().modified().unwrap();
            (e.file_name().into_string().unwrap(), t)
        })
        .collect()
}

/// The same sources built from nothing, in the same place.
fn clean(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let kept = dir.with_extension("kept");
    fs::rename(dir.join("build"), &kept).unwrap();
    fs::create_dir(dir.join("build")).unwrap();
    ok(dir, &["Doxyfile"]);
    let x = xml(&dir.join("build/xml"));
    fs::remove_dir_all(dir.join("build")).unwrap();
    fs::rename(&kept, dir.join("build")).unwrap();
    x
}

fn start() -> PathBuf {
    let dir = temp("edit");
    copy(&fixtures().join("c99lib"), &dir);
    ok(&dir, &["Doxyfile"]);
    dir
}

fn names(v: &Value) -> Vec<String> {
    let mut n: Vec<String> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().trim_start_matches("xml/").to_string())
        .collect();
    n.sort();
    n
}

#[test]
fn every_scenario_matches_a_clean_build_and_stock() {
    let all = scenarios();
    assert_eq!(all.len(), 8);
    for s in &all {
        let id = s["id"].as_str().unwrap();
        let dir = start();
        let out = dir.join("build/xml");
        let (before, stamps) = (xml(&out), times(&out));
        std::thread::sleep(std::time::Duration::from_millis(20));
        apply(&dir, s);
        let text = ok(&dir, &["--explain", "Doxyfile"]);
        let after = xml(&out);
        assert_same(&clean(&dir), &after, id);

        let now = times(&out);
        let mut changed = Vec::new();
        let mut added = Vec::new();
        for (n, b) in &after {
            match before.get(n) {
                None => added.push(n.clone()),
                Some(old) if old != b => changed.push(n.clone()),
                Some(_) => assert_eq!(stamps[n], now[n], "{id}: {n} was rewritten"),
            }
        }
        assert_eq!(
            changed,
            names(&s["stock"]["changed"]),
            "{id}: changed files, {text}"
        );
        assert_eq!(added, names(&s["stock"]["added"]), "{id}: added files");

        // The report names exactly the files that changed.
        let mut told = names(&report(&dir)["affected"]);
        let mut both = [changed, added].concat();
        both.sort();
        told.sort();
        assert_eq!(told, both, "{id}: report");
    }
}

#[test]
fn an_unchanged_run_writes_nothing_and_says_why() {
    let dir = start();
    let out = dir.join("build/xml");
    let stamps = times(&out);
    std::thread::sleep(std::time::Duration::from_millis(20));
    // Touching a file does not count as a change; its contents decide.
    let h = dir.join("include/rl_core.h");
    fs::write(&h, fs::read(&h).unwrap()).unwrap();
    let text = ok(&dir, &["--explain", "Doxyfile"]);
    assert_eq!(stamps, times(&out));
    assert!(text.contains("unchanged"), "{text}");
    assert!(text.contains("content"), "{text}");
    let r = report(&dir);
    assert_eq!(r["result"], "unchanged");
    assert_eq!(r["affected"], serde_json::json!([]));
}

#[test]
fn deleting_a_header_retires_its_page() {
    let dir = start();
    let original = xml(&dir.join("build/xml"));
    let new = scenarios()
        .into_iter()
        .find(|s| s["id"] == "new-file")
        .unwrap();
    apply(&dir, &new);
    ok(&dir, &["Doxyfile"]);
    assert!(xml(&dir.join("build/xml")).contains_key("rl__format_8h.xml"));
    fs::remove_file(dir.join("include/rl_format.h")).unwrap();
    ok(&dir, &["Doxyfile"]);
    let now = xml(&dir.join("build/xml"));
    assert!(is_tombstone(&now["rl__format_8h.xml"]));
    assert_same(
        &original,
        &without_tombstones(now),
        "after deleting the header",
    );
    assert_eq!(
        report(&dir)["retired"],
        serde_json::json!(["xml/rl__format_8h.xml"])
    );
    // `--clean` removes the tombstone as well.
    ok(&dir, &["--clean", "Doxyfile"]);
    assert_same(&original, &xml(&dir.join("build/xml")), "after --clean");
}

fn small(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = temp(name);
    fs::create_dir(dir.join("build")).unwrap();
    for (n, text) in files {
        fs::create_dir_all(dir.join(n).parent().unwrap()).unwrap();
        fs::write(dir.join(n), text).unwrap();
    }
    fs::write(
        dir.join("Doxyfile"),
        "INPUT = inc\nRECURSIVE = YES\nEXTRACT_ALL = YES\nGENERATE_HTML = NO\nGENERATE_LATEX = NO\n\
         GENERATE_XML = YES\nOUTPUT_DIRECTORY = build\nFILE_PATTERNS = *.h\nXML_PROGRAMLISTING = NO\n",
    )
    .unwrap();
    dir
}

/// Found by the random edits: such headers made an earlier version run for ever.
/// Which declarations appear was checked against Doxygen 1.18.0.
#[test]
fn headers_that_include_themselves_or_each_other_end() {
    let dir = small(
        "cycle",
        &[
            (
                "inc/self.h",
                "#include \"self.h\"\n#include <self.h>\n#ifndef ONCE\n#define ONCE\nint first(void);\n\
                 #else\nint second(void);\n#endif\n",
            ),
            (
                "inc/one.h",
                "#include \"two.h\"\n#ifdef TWO\nint one_two(void);\n#endif\n#define ONE 1\n",
            ),
            (
                "inc/two.h",
                "#include \"one.h\"\n#ifdef ONE\nint two_one(void);\n#endif\n#define TWO 1\n",
            ),
        ],
    );
    ok(&dir, &["Doxyfile"]);
    let all: String = xml(&dir.join("build/xml"))
        .values()
        .map(|b| String::from_utf8_lossy(b).into_owned())
        .collect();
    for (n, there) in [
        ("first", false),
        ("second", true),
        ("one_two", true),
        ("two_one", true),
    ] {
        assert_eq!(all.contains(&format!("<name>{n}</name>")), there, "{n}");
    }
}

/// Unguarded headers can still multiply without a cycle; that is refused.
#[test]
fn includes_that_multiply_are_refused_with_a_location() {
    let files: Vec<(String, String)> = (0..24)
        .map(|i| {
            let next = format!("#include \"m{}.h\"\n", i + 1);
            (
                format!("inc/m{i}.h"),
                if i < 23 {
                    next.repeat(2)
                } else {
                    "int leaf(void);\n".into()
                },
            )
        })
        .collect();
    let list: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let dir = small("multiply", &list);
    let o = doxinc(&dir, &["Doxyfile"]);
    let text = String::from_utf8_lossy(&o.stderr).into_owned();
    assert_eq!(o.status.code(), Some(2), "{text}");
    assert!(
        text.contains("m0.h:1: error: this include opens more than"),
        "{text}"
    );
}

/// Includes that only resolve among the inputs depend on the list of inputs.
#[test]
fn a_new_input_can_change_what_an_include_means() {
    let dir = small(
        "tails",
        &[
            ("inc/one/conf.h", "#define ON 1\n"),
            (
                "inc/a.h",
                "#include <conf.h>\n#ifdef ON\nint on(void);\n#endif\n",
            ),
        ],
    );
    ok(&dir, &["Doxyfile"]);
    let page = |d: &Path| String::from_utf8(xml(&d.join("build/xml"))["a_8h.xml"].clone()).unwrap();
    assert!(page(&dir).contains("<name>on</name>"));
    // Now two inputs match, so neither is taken.
    fs::create_dir(dir.join("inc/two")).unwrap();
    fs::write(dir.join("inc/two/conf.h"), "#define OFF 1\n").unwrap();
    ok(&dir, &["Doxyfile"]);
    assert!(!page(&dir).contains("<name>on</name>"));
    assert_same(
        &clean(&dir),
        &without_tombstones(xml(&dir.join("build/xml"))),
        "ambiguous include",
    );
}
