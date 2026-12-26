//! Helpers shared by the integration tests.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

/// A fresh directory under Cargo's own temporary folder.
pub fn temp(name: &str) -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "{name}-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

pub fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            if e.file_name() != "build" && e.file_name() != "html" {
                copy(&e.path(), &t);
            }
        } else {
            fs::copy(e.path(), t).unwrap();
        }
    }
}

/// Run doxinc and stop it after 20 seconds, so that a hang fails the test.
pub fn doxinc(dir: &Path, args: &[&str]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_doxinc"))
        .args(args)
        .current_dir(dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    fn all(mut from: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut b = Vec::new();
            from.read_to_end(&mut b).unwrap();
            b
        })
    }
    let (out, err) = (
        all(child.stdout.take().unwrap()),
        all(child.stderr.take().unwrap()),
    );
    let begin = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if begin.elapsed() > Duration::from_secs(20) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("doxinc hangs in {}", dir.display());
        }
        std::thread::sleep(Duration::from_millis(3));
    };
    Output {
        status,
        stdout: out.join().unwrap(),
        stderr: err.join().unwrap(),
    }
}

pub fn ok(dir: &Path, args: &[&str]) -> String {
    let o = doxinc(dir, args);
    let text =
        String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
    assert!(o.status.success(), "{}: {text}", dir.display());
    text
}

/// Every XML file by name.
pub fn xml(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let Ok(list) = fs::read_dir(dir) else {
        return out;
    };
    for e in list {
        let e = e.unwrap();
        let n = e.file_name().into_string().unwrap();
        assert!(n.ends_with(".xml"), "stray file {n} in the output");
        out.insert(n, fs::read(e.path()).unwrap());
    }
    out
}

/// A retired file is kept, empty, so that Breathe does not stop on it.
pub fn is_tombstone(b: &[u8]) -> bool {
    !String::from_utf8_lossy(b).contains("<compounddef")
        && !String::from_utf8_lossy(b).contains("<doxygenindex")
}

pub fn without_tombstones(x: BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    x.into_iter().filter(|(_, b)| !is_tombstone(b)).collect()
}

/// Fail with the first differing file and line rather than whole documents.
pub fn assert_same(a: &BTreeMap<String, Vec<u8>>, b: &BTreeMap<String, Vec<u8>>, what: &str) {
    let (ka, kb): (Vec<_>, Vec<_>) = (a.keys().collect(), b.keys().collect());
    assert_eq!(ka, kb, "{what}: file sets differ");
    for (n, x) in a {
        let y = &b[n];
        if x != y {
            let (x, y) = (String::from_utf8_lossy(x), String::from_utf8_lossy(y));
            let l = x
                .lines()
                .zip(y.lines())
                .position(|(p, q)| p != q)
                .unwrap_or(0);
            panic!(
                "{what}: {n} differs at line {}:\n  {}\n  {}",
                l + 1,
                x.lines().nth(l).unwrap_or(""),
                y.lines().nth(l).unwrap_or("")
            );
        }
    }
}

pub fn report(dir: &Path) -> serde_json::Value {
    serde_json::from_slice(&fs::read(dir.join("build/.doxinc/last-run.json")).unwrap()).unwrap()
}
