//! Puts the compiler, parser and source versions into the binary, because
//! cached results are only valid for the build that produced them.

use std::fmt::Write;
use std::path::Path;
use std::process::Command;

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").expect("set by Cargo");
    let rustc = std::env::var("RUSTC").expect("set by Cargo");
    let version = Command::new(rustc)
        .arg("--version")
        .output()
        .expect("rustc runs");
    let mut id = String::from_utf8_lossy(&version.stdout).trim().to_string();

    let lock_path = Path::new(&dir).join("../../Cargo.lock");
    let lock = std::fs::read_to_string(&lock_path).expect("Cargo.lock is committed");
    for name in ["tree-sitter", "tree-sitter-c"] {
        let version = lock
            .split("[[package]]")
            .find(|p| p.contains(&format!("name = \"{name}\"\n")))
            .and_then(|p| p.split("version = \"").nth(1))
            .and_then(|p| p.split('"').next())
            .unwrap_or("unknown");
        let _ = write!(id, "; {name} {version}");
    }

    let src = Path::new(&dir).join("src");
    let mut files: Vec<_> = std::fs::read_dir(&src)
        .expect("src exists")
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for f in &files {
        for b in std::fs::read(f).expect("source is readable") {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    let _ = write!(id, "; source {h:016x}");
    println!("cargo:rustc-env=DOXINC_BUILD={id}");
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-changed={}", lock_path.display());
}
