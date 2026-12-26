//! State kept between runs, in `<OUTPUT_DIRECTORY>/.doxinc/`.

use crate::md5;
use crate::model::FileFacts;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

const MAGIC: &str = "doxinc-state 1";

/// What one input file produced, and everything that result depended on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub abs: String,
    pub shown: String,
    pub hash: String,
    /// Included file to hash of its preprocessor directives.
    pub deps: BTreeMap<String, String>,
    /// Paths searched for an include that did not exist.
    pub misses: Vec<String>,
    /// Includes looked up among the inputs, with the input found.
    pub tails: BTreeMap<String, Option<String>>,
    pub facts: FileFacts,
    pub member_fps: Vec<String>,
    pub compound_fps: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutEntry {
    pub hash: String,
    pub size: u64,
    pub mtime: u128,
    pub plan: String,
    /// Indices into `Header::keys`.
    pub reads: Vec<u32>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct Header {
    pub build: String,
    pub config: BTreeMap<String, String>,
    /// Macros defined by each file, to name the ones that changed.
    pub macros: BTreeMap<String, BTreeMap<String, String>>,
    /// Names the outputs looked up, with the fingerprint of the answer.
    pub keys: Vec<(String, String)>,
    pub outputs: BTreeMap<String, OutEntry>,
    /// Emptied files left where a retired output used to be.
    pub tombstones: Vec<String>,
}

pub struct State {
    pub header: Header,
    pub files: Vec<FileEntry>,
    /// Serialized form of each file, so unchanged ones are not encoded again.
    pub raw: Vec<String>,
}

/// `Ok(None)` means there is no earlier state; `Err` says why it is unusable.
pub fn load(path: &Path, threads: usize) -> Result<Option<State>, String> {
    let text = match std::fs::read(path) {
        Ok(b) => String::from_utf8(b).map_err(|_| "the cache is corrupted (not text)")?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("the cache cannot be read: {e}")),
    };
    let (first, body) = text
        .split_once('\n')
        .ok_or("the cache is corrupted (no header)")?;
    let sum = first
        .strip_prefix(MAGIC)
        .ok_or("the cache has another format")?;
    if sum.trim() != md5::hex(body.as_bytes()) {
        return Err("the cache is corrupted (checksum mismatch)".into());
    }
    let mut lines = body.lines();
    let header: Header = lines
        .next()
        .and_then(|l| serde_json::from_str(l).ok())
        .ok_or("the cache is corrupted (header)")?;
    let raw: Vec<String> = lines.map(str::to_string).collect();
    let files = crate::run::par(threads, &raw, |l| serde_json::from_str::<FileEntry>(l));
    let files = files
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("the cache is corrupted ({e})"))?;
    Ok(Some(State { header, files, raw }))
}

pub fn save(path: &Path, header: &Header, raw: &[String]) -> io::Result<()> {
    let mut body = serde_json::to_string(header)?;
    body.push('\n');
    for r in raw {
        body.push_str(r);
        body.push('\n');
    }
    let text = format!("{MAGIC} {}\n{body}", md5::hex(body.as_bytes()));
    write_atomic(path, text.as_bytes())
}

/// Write beside the target, then rename over it. Readers see the old content or
/// the new content, never a part.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("doxinc-tmp");
    std::fs::write(&tmp, bytes)?;
    // Another process, often an indexer or virus scanner, may hold the target
    // open for a moment on Windows.
    let mut wait = 1;
    loop {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) if wait > 200 => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
            Err(_) => {
                std::thread::sleep(std::time::Duration::from_millis(wait));
                wait *= 2;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn damage_is_detected() {
        let dir = std::env::temp_dir().join(format!("doxinc-cache-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("state");
        assert!(load(&p, 1).unwrap().is_none());
        save(&p, &Header::default(), &[]).unwrap();
        assert!(load(&p, 1).unwrap().is_some());
        let mut b = std::fs::read(&p).unwrap();
        let n = b.len() - 5;
        b[n] ^= 1;
        std::fs::write(&p, &b).unwrap();
        assert!(load(&p, 1).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
