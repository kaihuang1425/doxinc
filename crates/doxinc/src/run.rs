//! One run: read inputs, reuse what is still valid, publish what changed.

use crate::cache::{self, FileEntry, Header, OutEntry, State};
use crate::config::{Config, Diag};
use crate::discover::{self, Input};
use crate::emit::{self, Rendered, Unit};
use crate::model::Member;
use crate::preproc::{self, Sources};
use crate::world::{FileInput, World};
use crate::{extract, fp, md5};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, UNIX_EPOCH};

pub const BUILD: &str = env!("DOXINC_BUILD");

/// Left where a retired output used to be. Breathe stops with an error when a
/// file it once read has disappeared, so the file stays, without content.
const TOMBSTONE: &str = "<?xml version='1.0' encoding='UTF-8' standalone='no'?>\n<doxygen xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:noNamespaceSchemaLocation=\"compound.xsd\" version=\"1.18.0\" xml:lang=\"en-US\">\n</doxygen>\n";

/// Map in parallel, keeping order.
pub fn par<T: Sync, U: Send>(threads: usize, items: &[T], f: impl Fn(&T) -> U + Sync) -> Vec<U> {
    let n = threads.clamp(1, items.len().max(1));
    if n == 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    let mut parts: Vec<(usize, U)> = std::thread::scope(|s| {
        let work: Vec<_> = (0..n)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        let Some(x) = items.get(i) else { break };
                        out.push((i, f(x)));
                    }
                    out
                })
            })
            .collect();
        work.into_iter()
            .flat_map(|h| h.join().expect("worker panicked"))
            .collect()
    });
    parts.sort_by_key(|p| p.0);
    parts.into_iter().map(|p| p.1).collect()
}

#[derive(Debug, Serialize)]
pub struct Because {
    pub file: String,
    pub reasons: Vec<String>,
}

#[derive(Debug, Default, Serialize)]
pub struct Report {
    pub tool: String,
    /// `built`, `updated` or `unchanged`.
    pub result: String,
    /// Why earlier work could not be used at all, if that was the case.
    pub full_rebuild: Option<String>,
    pub inputs: usize,
    pub parsed: Vec<Because>,
    pub outputs: usize,
    pub rendered: Vec<Because>,
    pub written: Vec<String>,
    pub retired: Vec<String>,
    /// Every published file that changed: `written` and `retired`.
    pub affected: Vec<String>,
    pub warnings: Vec<String>,
    pub public_symbols: usize,
    pub threads: usize,
    pub milliseconds: BTreeMap<String, f64>,
}

pub enum Failure {
    /// The Doxyfile asks for something doxinc does not do.
    Config(Vec<Diag>),
    /// An input uses C or markup doxinc does not support.
    Input(Vec<Diag>),
    Io(String),
}

pub struct Options {
    pub clean: bool,
    pub threads: Option<usize>,
}

struct Clock {
    at: Instant,
    ms: BTreeMap<String, f64>,
}

impl Clock {
    fn lap(&mut self, name: &str) {
        let now = Instant::now();
        let ms = (now - self.at).as_secs_f64() * 1000.0;
        self.ms.insert(name.into(), (ms * 1000.0).round() / 1000.0);
        self.at = now;
    }
}

fn mtime(m: &std::fs::Metadata) -> u128 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos())
}

/// Names whose definitions differ between two macro tables.
fn macro_diff(a: Option<&BTreeMap<String, String>>, b: &BTreeMap<String, String>) -> Vec<String> {
    let empty = BTreeMap::new();
    let a = a.unwrap_or(&empty);
    let names: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    names
        .into_iter()
        .filter(|n| a.get(*n) != b.get(*n))
        .cloned()
        .collect()
}

fn few(v: &[String]) -> String {
    let n = 5;
    let mut s = v.iter().take(n).cloned().collect::<Vec<_>>().join(", ");
    if v.len() > n {
        s.push_str(&format!(" and {} more", v.len() - n));
    }
    s
}

struct Parsed {
    entry: FileEntry,
    raw: Option<String>,
    reasons: Vec<String>,
}

/// A path as short as it can be from here, for messages.
fn near(path: &str) -> &str {
    let here = std::env::current_dir().unwrap_or_default();
    let here = here.to_string_lossy().replace('\\', "/");
    path.strip_prefix(&here)
        .and_then(|p| p.strip_prefix('/'))
        .unwrap_or(path)
}

/// Reasons an earlier result for this file cannot be reused.
fn stale(old: &State, e: &FileEntry, hash: &str, src: &Sources) -> Vec<String> {
    let mut why = Vec::new();
    if e.hash != hash {
        why.push("its content changed".to_string());
    }
    for (path, was) in &e.deps {
        match src.skeleton(path) {
            None => why.push(format!("included file {} is gone", near(path))),
            Some(s) if s.hash != *was => {
                let names = macro_diff(old.header.macros.get(path), &s.macros());
                why.push(if names.is_empty() {
                    format!("preprocessor directives in {} changed", near(path))
                } else {
                    format!("macros changed in included {}: {}", near(path), few(&names))
                });
            }
            Some(_) => {}
        }
    }
    for m in &e.misses {
        if Path::new(m).is_file() {
            why.push(format!("include file {} now exists", near(m)));
        }
    }
    for (spec, was) in &e.tails {
        if src.by_tail(spec) != *was {
            why.push(format!("another input now matches `#include <{spec}>`"));
        }
    }
    why
}

fn parse_one(cfg: &Config, src: &Sources, f: &Input, text: &str, hash: String) -> FileEntry {
    let abs = f.abs.to_string_lossy().into_owned();
    let pre = preproc::run(cfg, src, &abs, text);
    let facts = extract::run(cfg, &f.shown, &pre);
    FileEntry {
        abs,
        shown: f.shown.clone(),
        hash,
        deps: pre.deps,
        misses: pre.misses.into_iter().collect(),
        tails: pre.tails,
        member_fps: facts.members.iter().map(fp::of::<Member>).collect(),
        compound_fps: facts.compounds.iter().map(fp::of).collect(),
        facts,
    }
}

/// Symbols of a file with their fingerprints, to name the ones that changed.
fn symbols(e: &FileEntry) -> BTreeMap<(String, usize), &String> {
    let mut seen: HashMap<&str, usize> = HashMap::new();
    let members = e.facts.members.iter().map(|m| m.name.as_str());
    let compounds = e.facts.compounds.iter().map(|c| c.shown.as_str());
    members
        .zip(&e.member_fps)
        .chain(compounds.zip(&e.compound_fps))
        .map(|(n, f)| {
            let k = seen.entry(n).or_default();
            *k += 1;
            ((n.to_string(), *k), f)
        })
        .collect()
}

fn changed_symbols(old: Option<&FileEntry>, new: &FileEntry) -> Vec<String> {
    let b = symbols(new);
    let a = old.map(symbols).unwrap_or_default();
    let names: BTreeSet<&(String, usize)> = a.keys().chain(b.keys()).collect();
    let mut v: Vec<String> = names
        .into_iter()
        .filter(|n| a.get(*n) != b.get(*n))
        .map(|n| n.0.clone())
        .collect();
    v.dedup();
    v
}

fn unit_symbols(w: &World, u: Unit) -> Vec<String> {
    let member = |i: &usize| w.members[*i].m.name.clone();
    match u {
        Unit::Compound(i) => {
            let c = &w.compounds[i];
            let mut v: Vec<String> = c.members.iter().map(member).collect();
            v.push(c.c.shown.clone());
            v
        }
        Unit::File(i) => w.file_members[i].iter().map(member).collect(),
        Unit::Group(i) => w.groups[i].members.iter().map(member).collect(),
        _ => Vec::new(),
    }
}

fn key_name(k: &str) -> String {
    match k.split_at(1) {
        ("r", f) => format!("the include graph of {f}"),
        ("g", g) => format!("group {g}"),
        (_, n) => n.to_string(),
    }
}

/// Files as they are on disk now, without opening them.
fn listing(dir: &Path) -> HashMap<String, (u64, u128)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return HashMap::new();
    };
    rd.flatten()
        .filter_map(|e| {
            let m = e.metadata().ok()?;
            let name = e.file_name().into_string().ok()?;
            m.is_file().then(|| (name, (m.len(), mtime(&m))))
        })
        .collect()
}

/// Test hook: stop the process after some writes, as a power cut would.
fn maybe_crash(done: usize) {
    if cfg!(debug_assertions)
        && let Ok(n) = std::env::var("DOXINC_TEST_CRASH_AFTER")
        && n.parse() == Ok(done)
    {
        std::process::abort();
    }
}

#[allow(clippy::too_many_lines)]
pub fn run(doxyfile: &Path, base: &Path, opt: &Options) -> Result<Report, Failure> {
    let begin = Instant::now();
    let mut clock = Clock {
        at: begin,
        ms: BTreeMap::new(),
    };
    let io = |what: &str, e: std::io::Error| Failure::Io(format!("{what}: {e}"));
    let cfg = Config::load(doxyfile, base).map_err(Failure::Config)?;
    let inputs = discover::inputs(&cfg).map_err(|d| Failure::Config(vec![d]))?;
    let threads = opt.threads.unwrap_or_else(|| {
        if cfg.threads > 1 {
            cfg.threads
        } else {
            std::thread::available_parallelism().map_or(1, usize::from)
        }
    });

    let xml = cfg.xml_dir();
    let work = cfg.output_root().join(".doxinc");
    for d in [&xml, &work] {
        std::fs::create_dir_all(d).map_err(|e| io(&d.display().to_string(), e))?;
    }
    // Released by the system if the process dies.
    let lock_path = work.join("lock");
    let lock = std::fs::File::create(&lock_path).map_err(|e| io("lock", e))?;
    lock.lock().map_err(|e| io("lock", e))?;

    let state_path = work.join("state");
    let journal = work.join("publishing");
    let interrupted = std::fs::read_to_string(&journal).ok();

    let mut full: Option<String> = None;
    let mut old: Option<State> = None;
    if opt.clean {
        full = Some("--clean was given".into());
        // Still needed to retire files that are no longer produced.
        old = cache::load(&state_path, threads).ok().flatten();
    } else {
        match cache::load(&state_path, threads) {
            Ok(Some(s)) => old = Some(s),
            Ok(None) => full = Some("there is no cache yet".into()),
            Err(e) => full = Some(e),
        }
    }
    if full.is_none()
        && let Some(s) = &old
    {
        if s.header.build != BUILD {
            full = Some(format!(
                "doxinc, its compiler or its parser changed (was: {})",
                s.header.build
            ));
        } else {
            // INPUT and its filters only choose files; the rest affects parsing.
            let chooses = ["INPUT", "FILE_PATTERNS", "RECURSIVE", "EXCLUDE"];
            let keys: Vec<String> = cfg
                .effective
                .iter()
                .filter(|(k, v)| {
                    !chooses.contains(&k.as_str()) && s.header.config.get(*k) != Some(v)
                })
                .map(|(k, _)| k.clone())
                .collect();
            if !keys.is_empty() {
                full = Some(format!("configuration changed: {}", keys.join(", ")));
            }
        }
    }
    clock.lap("load");

    // Inputs.
    let paths: Vec<String> = inputs
        .iter()
        .map(|f| f.abs.to_string_lossy().into_owned())
        .collect();
    let src = Sources::new(paths.iter().map(String::as_str));
    let reusable: HashMap<&str, usize> = match (&old, &full) {
        (Some(s), None) => s
            .files
            .iter()
            .enumerate()
            .map(|(i, f)| (f.abs.as_str(), i))
            .collect(),
        _ => HashMap::new(),
    };
    let parsed: Vec<Result<Parsed, Diag>> = par(threads, &inputs, |f| {
        let fail = |msg: String| Diag {
            file: f.shown.clone(),
            line: 0,
            msg,
        };
        let bytes = std::fs::read(&f.abs).map_err(|e| fail(e.to_string()))?;
        let hash = md5::hex(&bytes);
        let abs = f.abs.to_string_lossy();
        let mut reasons = Vec::new();
        if let (Some(s), Some(&i)) = (&old, reusable.get(abs.as_ref())) {
            let e = &s.files[i];
            reasons = stale(s, e, &hash, &src);
            if e.shown != f.shown {
                reasons.push("its displayed path changed".into());
            }
            if reasons.is_empty() {
                return Ok(Parsed {
                    entry: e.clone(),
                    raw: Some(s.raw[i].clone()),
                    reasons,
                });
            }
        } else if full.is_none() {
            reasons.push("it is a new input".into());
        } else {
            reasons.push("full rebuild".into());
        }
        let text = String::from_utf8(bytes).map_err(|_| fail("not valid UTF-8".into()))?;
        let text = preproc::clean(&text);
        Ok(Parsed {
            entry: parse_one(&cfg, &src, f, &text, hash),
            raw: None,
            reasons,
        })
    });
    let mut files = Vec::with_capacity(parsed.len());
    let mut diags = Vec::new();
    for p in parsed {
        match p {
            Ok(p) => {
                diags.extend(p.entry.facts.errors.iter().map(|(line, msg)| Diag {
                    file: p.entry.shown.clone(),
                    line: *line,
                    msg: msg.clone(),
                }));
                files.push(p);
            }
            Err(d) => diags.push(d),
        }
    }
    if !diags.is_empty() {
        // Nothing has been published; earlier output stays as it was.
        return Err(Failure::Input(diags));
    }
    clock.lap("parse");

    // Symbol graph.
    let views: Vec<FileInput> = files
        .iter()
        .map(|p| FileInput {
            abs: p.entry.abs.clone(),
            facts: &p.entry.facts,
            member_fps: &p.entry.member_fps,
            compound_fps: &p.entry.compound_fps,
        })
        .collect();
    let world = World::build(&cfg, &views);
    clock.lap("link");

    // Decide what to render.
    let units = emit::units(&world);
    let names: Vec<String> = units
        .iter()
        .map(|&u| format!("{}.xml", emit::refid(&world, u)))
        .collect();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for (i, n) in names.iter().enumerate() {
        if let Some(first) = seen.insert(n.to_lowercase(), i) {
            // For example the same struct in two platform headers. Doxygen mixes
            // the members of both into one page.
            let (file, line) = emit::source(&world, units[i]);
            let (other, at) = emit::source(&world, units[first]);
            return Err(Failure::Input(vec![Diag {
                file,
                line,
                msg: format!(
                    "this symbol needs the same output file as {other}:{at} ({n}); EXCLUDE one of them"
                ),
            }]));
        }
    }
    let plans = par(threads, &units, |&u| emit::plan(&world, u));
    let keep = match (&old, &full) {
        (Some(s), None) => Some(s),
        _ => None,
    };
    let new_keys: Vec<String> = keep.map_or(Vec::new(), |s| {
        par(threads, &s.header.keys, |(k, _)| fp::of(&world.probe(k)))
    });
    let mut changed_names: BTreeSet<String> = BTreeSet::new();
    if let Some(s) = keep {
        let before: HashMap<&str, &FileEntry> =
            s.files.iter().map(|f| (f.abs.as_str(), f)).collect();
        for p in files.iter().filter(|p| p.raw.is_none()) {
            changed_names.extend(changed_symbols(
                before.get(p.entry.abs.as_str()).copied(),
                &p.entry,
            ));
        }
    }
    let disk = listing(&xml);
    let mut todo: Vec<(usize, Vec<String>)> = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let mut why = Vec::new();
        match keep.map(|s| (s, s.header.outputs.get(name))) {
            None => why.push("full rebuild".to_string()),
            Some((_, None)) => why.push("it is new".to_string()),
            Some((s, Some(o))) => {
                if units[i] == Unit::Index {
                    // Cheap, and only written if its text changes.
                    why.push("the index is always checked".to_string());
                } else if o.plan != plans[i] {
                    let mut own = unit_symbols(&world, units[i]);
                    own.retain(|n| changed_names.contains(n));
                    own.dedup();
                    why.push(if own.is_empty() {
                        "its description, member list, includes or groups changed".to_string()
                    } else {
                        format!("documented symbols changed: {}", few(&own))
                    });
                }
                let refs: Vec<String> = o
                    .reads
                    .iter()
                    .filter(|&&k| s.header.keys[k as usize].1 != new_keys[k as usize])
                    .map(|&k| key_name(&s.header.keys[k as usize].0))
                    .collect();
                if !refs.is_empty() {
                    why.push(format!("names it refers to changed: {}", few(&refs)));
                }
                let same = |e: &OutEntry| {
                    std::fs::read(xml.join(name)).is_ok_and(|b| md5::hex(&b) == e.hash)
                };
                match disk.get(name) {
                    None => why.push("the published file is missing".to_string()),
                    // After an interrupted run no timestamp is trusted.
                    Some(d) if (interrupted.is_some() || *d != (o.size, o.mtime)) && !same(o) => {
                        why.push(
                            "the published file was modified or left by an interrupted run"
                                .to_string(),
                        );
                    }
                    Some(_) => {}
                }
            }
        }
        if !why.is_empty() {
            todo.push((i, why));
        }
    }
    clock.lap("plan");
    let done: Vec<Rendered> = par(threads, &todo, |(i, _)| emit::render(&world, units[*i]));
    clock.lap("render");

    // Publish: only files whose bytes differ, the index last.
    let hashes = par(threads, &done, |r| md5::hex(r.xml.as_bytes()));
    let differs: Vec<bool> = par(
        threads,
        &todo.iter().zip(&done).collect::<Vec<_>>(),
        |((i, _), r)| std::fs::read(xml.join(&names[*i])).map_or(true, |b| b != r.xml.as_bytes()),
    );
    let produced: HashSet<&str> = names.iter().map(String::as_str).collect();
    let mut tombstones: BTreeSet<String> = BTreeSet::new();
    let mut retired: Vec<String> = Vec::new();
    let mut removed: Vec<String> = Vec::new();
    if let Some(s) = &old {
        for n in &s.header.tombstones {
            if !produced.contains(n.as_str()) {
                if opt.clean {
                    removed.push(n.clone());
                } else {
                    tombstones.insert(n.clone());
                }
            }
        }
        retired.extend(
            s.header
                .outputs
                .keys()
                .filter(|n| !produced.contains(n.as_str()))
                .cloned(),
        );
    }
    for n in interrupted.iter().flat_map(|t| t.lines()) {
        if !produced.contains(n)
            && !tombstones.contains(n)
            && !retired.iter().any(|r| r == n)
            && disk.contains_key(n)
        {
            retired.push(n.to_string());
        }
    }
    let writes: Vec<usize> = (0..todo.len()).filter(|&k| differs[k]).collect();
    if !(writes.is_empty() && retired.is_empty() && removed.is_empty()) {
        let mut list: String = writes
            .iter()
            .map(|&k| format!("{}\n", names[todo[k].0]))
            .collect();
        list.extend(retired.iter().map(|r| format!("{r}\n")));
        if let Some(t) = &interrupted {
            list.push_str(t);
        }
        std::fs::write(&journal, list).map_err(|e| io("journal", e))?;
        let (last, first): (Vec<usize>, Vec<usize>) = writes
            .iter()
            .partition(|&&k| units[todo[k].0] == Unit::Index);
        let count = AtomicUsize::new(0);
        for batch in [first, last] {
            let r = par(
                if cfg!(debug_assertions) { 1 } else { threads },
                &batch,
                |&k| {
                    let r =
                        cache::write_atomic(&xml.join(&names[todo[k].0]), done[k].xml.as_bytes());
                    maybe_crash(count.fetch_add(1, Ordering::Relaxed) + 1);
                    r
                },
            );
            for r in r {
                r.map_err(|e| io("publish", e))?;
            }
        }
        for n in &retired {
            if opt.clean {
                removed.push(n.clone());
            } else {
                cache::write_atomic(&xml.join(n), TOMBSTONE.as_bytes())
                    .map_err(|e| io("retire", e))?;
                tombstones.insert(n.clone());
            }
        }
        for n in &removed {
            let _ = std::fs::remove_file(xml.join(n));
        }
    }
    clock.lap("publish");

    // Commit the state.
    let after = listing(&xml);
    let mut keys: BTreeMap<String, (u32, String)> = BTreeMap::new();
    let mut outputs: BTreeMap<String, OutEntry> = BTreeMap::new();
    let mut fresh: HashMap<usize, usize> = HashMap::new();
    for (k, (i, _)) in todo.iter().enumerate() {
        fresh.insert(*i, k);
    }
    let mut all_reads: Vec<Vec<&str>> = Vec::with_capacity(names.len());
    let mut warnings: Vec<String> = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let (size, time) = after.get(name).copied().unwrap_or_default();
        let (hash, plan, reads, warns) = if let Some(&k) = fresh.get(&i) {
            (
                hashes[k].clone(),
                plans[i].clone(),
                done[k].reads.iter().map(String::as_str).collect(),
                done[k].warnings.clone(),
            )
        } else {
            let s = keep.expect("only cached outputs are skipped");
            let o = &s.header.outputs[name];
            let r = o
                .reads
                .iter()
                .map(|&r| s.header.keys[r as usize].0.as_str())
                .collect();
            (o.hash.clone(), o.plan.clone(), r, o.warnings.clone())
        };
        warnings.extend(warns.iter().cloned());
        all_reads.push(reads);
        outputs.insert(
            name.clone(),
            OutEntry {
                hash,
                size,
                mtime: time,
                plan,
                reads: Vec::new(),
                warnings: warns,
            },
        );
    }
    for r in all_reads.iter().flatten() {
        if !keys.contains_key(*r) {
            keys.insert((*r).to_string(), (0, String::new()));
        }
    }
    let known: HashMap<&str, &String> = keep.map_or(HashMap::new(), |s| {
        s.header
            .keys
            .iter()
            .zip(&new_keys)
            .map(|((k, _), v)| (k.as_str(), v))
            .collect()
    });
    for (n, (k, slot)) in keys.iter_mut().enumerate() {
        slot.0 = n as u32;
        slot.1 = known
            .get(k.as_str())
            .map_or_else(|| fp::of(&world.probe(k)), |v| (*v).clone());
    }
    for (name, reads) in names.iter().zip(&all_reads) {
        if let Some(o) = outputs.get_mut(name) {
            o.reads = reads.iter().map(|r| keys[*r].0).collect();
        }
    }
    let mut macros = BTreeMap::new();
    for path in files.iter().flat_map(|p| p.entry.deps.keys()) {
        if !macros.contains_key(path)
            && let Some(s) = src.skeleton(path)
        {
            macros.insert(path.clone(), s.macros());
        }
    }
    for p in &files {
        warnings.extend(
            p.entry
                .facts
                .warnings
                .iter()
                .map(|(l, m)| format!("{}:{l}: {m}", p.entry.shown)),
        );
    }
    warnings.extend(world.warnings.iter().cloned());
    warnings.sort();
    warnings.dedup();
    let public_symbols = world.members.len()
        + world.compounds.len()
        + world
            .members
            .iter()
            .map(|m| m.m.values.len())
            .sum::<usize>();
    let header = Header {
        build: BUILD.to_string(),
        config: cfg.effective.clone(),
        macros,
        keys: keys.into_iter().map(|(k, (_, f))| (k, f)).collect(),
        outputs,
        tombstones: tombstones.into_iter().collect(),
    };
    let raw: Vec<String> = par(threads, &files, |p| {
        p.raw
            .clone()
            .unwrap_or_else(|| serde_json::to_string(&p.entry).expect("facts are plain data"))
    });
    let unchanged = full.is_none()
        && interrupted.is_none()
        && files.iter().all(|p| p.raw.is_some())
        && keep.is_some_and(|s| {
            s.files.len() == files.len()
                && s.header.config == header.config
                && s.header.outputs.len() == header.outputs.len()
                && s.header
                    .outputs
                    .iter()
                    .zip(&header.outputs)
                    .all(|(a, b)| a.0 == b.0 && a.1.hash == b.1.hash && a.1.mtime == b.1.mtime)
        });
    if !unchanged {
        cache::save(&state_path, &header, &raw).map_err(|e| io("cache", e))?;
    }
    if journal.exists() {
        std::fs::remove_file(&journal).map_err(|e| io("journal", e))?;
    }
    clock.lap("commit");
    clock
        .ms
        .insert("total".into(), begin.elapsed().as_secs_f64() * 1000.0);

    let written: Vec<String> = writes.iter().map(|&k| names[todo[k].0].clone()).collect();
    let mut affected = written.clone();
    affected.extend(retired.iter().cloned());
    affected.extend(removed.iter().filter(|r| !retired.contains(r)).cloned());
    affected.sort();
    affected.dedup();
    let dir = |n: &String| -> String { format!("{}/{n}", cfg.xml_output) };
    let report = Report {
        tool: format!("doxinc {} ({BUILD})", env!("CARGO_PKG_VERSION")),
        result: if full.is_some() {
            "built"
        } else if affected.is_empty() {
            "unchanged"
        } else {
            "updated"
        }
        .into(),
        full_rebuild: full,
        inputs: files.len(),
        parsed: files
            .iter()
            .filter(|p| p.raw.is_none())
            .map(|p| Because {
                file: p.entry.shown.clone(),
                reasons: p.reasons.clone(),
            })
            .collect(),
        outputs: names.len(),
        rendered: todo
            .iter()
            .map(|(i, why)| Because {
                file: dir(&names[*i]),
                reasons: why.clone(),
            })
            .collect(),
        written: written.iter().map(dir).collect(),
        retired: retired.iter().map(dir).collect(),
        affected: affected.iter().map(dir).collect(),
        warnings,
        public_symbols,
        threads,
        milliseconds: clock.ms,
    };
    let json = serde_json::to_string_pretty(&report).expect("report is plain data");
    std::fs::write(work.join("last-run.json"), json).map_err(|e| io("report", e))?;
    Ok(report)
}
