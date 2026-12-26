//! Random edits to a small library. After each one the incremental output must
//! be the same, byte for byte, as a clean build of the same sources.

mod common;
use common::*;
use std::fmt::Write;
use std::fs;
use std::path::Path;

struct Rng(u64);
impl Rng {
    fn next(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Everything about the library that an edit can change.
#[derive(Clone)]
struct Lib {
    files: Vec<Option<File>>,
    flag: bool,
    extract_all: bool,
}

#[derive(Clone)]
struct File {
    dir: usize,
    include: Option<usize>,
    group: Option<usize>,
    ty: usize,
    items: Vec<Item>,
}

#[derive(Clone)]
struct Item {
    kind: usize,
    name: usize,
    mention: usize,
    style: usize,
}

const NAMES: usize = 9;

fn file(r: &mut Rng) -> File {
    File {
        dir: r.next(2),
        include: (r.next(2) == 0).then(|| r.next(6)),
        group: (r.next(2) == 0).then(|| r.next(3)),
        ty: r.next(3),
        items: (0..1 + r.next(4)).map(|_| item(r)).collect(),
    }
}

fn item(r: &mut Rng) -> Item {
    Item {
        kind: r.next(8),
        name: r.next(NAMES),
        mention: r.next(NAMES),
        style: r.next(8),
    }
}

fn edit(l: &mut Lib, r: &mut Rng) -> String {
    let i = r.next(l.files.len());
    let what = r.next(12);
    match (what, &mut l.files[i]) {
        (0, _) => {
            l.flag = !l.flag;
            return "flag".into();
        }
        (1, _) => {
            l.extract_all = !l.extract_all;
            return "EXTRACT_ALL".into();
        }
        (2 | 3, f @ Some(_)) => {
            *f = None;
            return format!("delete f{i}.h");
        }
        (_, f @ None) => {
            *f = Some(file(r));
            return format!("add f{i}.h");
        }
        (4, Some(f)) => f.include = (r.next(3) > 0).then(|| r.next(6)),
        (5, Some(f)) => f.group = (r.next(3) > 0).then(|| r.next(3)),
        (6, Some(f)) => f.ty = r.next(3),
        (7, Some(f)) => f.items.push(item(r)),
        (8, Some(f)) if f.items.len() > 1 => {
            let k = r.next(f.items.len());
            f.items.remove(k);
        }
        (9, Some(f)) => {
            let k = r.next(f.items.len());
            f.items[k].name = r.next(NAMES);
        }
        (10, Some(f)) => {
            let k = r.next(f.items.len());
            f.items[k].style = r.next(8);
        }
        (_, Some(f)) => {
            let k = r.next(f.items.len());
            f.items[k].mention = r.next(NAMES);
        }
    }
    format!("change f{i}.h ({what})")
}

fn write(l: &Lib, dir: &Path) {
    let _ = fs::remove_dir_all(dir.join("inc"));
    for d in ["a", "b"] {
        fs::create_dir_all(dir.join("inc").join(d)).unwrap();
    }
    fs::write(
        dir.join("Doxyfile"),
        format!(
            "INPUT = inc\nFILE_PATTERNS = *.h\nRECURSIVE = YES\nGENERATE_HTML = NO\nGENERATE_LATEX = NO\n\
             GENERATE_XML = YES\nXML_PROGRAMLISTING = NO\nOUTPUT_DIRECTORY = build\nJAVADOC_AUTOBRIEF = YES\n\
             MACRO_EXPANSION = YES\nEXTRACT_STATIC = YES\nEXTRACT_ALL = {}\nPREDEFINED = {}\n",
            if l.extract_all { "YES" } else { "NO" },
            if l.flag { "FLAG=1" } else { "" }
        ),
    )
    .unwrap();
    for (i, f) in l.files.iter().enumerate() {
        let Some(f) = f else { continue };
        let mut t = format!(
            "/** @file\n * File {i}, see n{}() and struct s{}. */\n",
            i % NAMES,
            i % 5
        );
        if let Some(k) = f.include {
            let _ = writeln!(t, "#include \"f{k}.h\"\n#include <a/f{k}.h>");
        }
        let _ = writeln!(t, "#define T{i} {}", ["int", "long", "struct s1 *"][f.ty]);
        if let Some(g) = f.group {
            let _ = writeln!(
                t,
                "/** @addtogroup g{g} Group {g}\n * Text about n{i}().\n *\n * # Part {i}\n *\n * Uses s{i}.\n * @todo Test n{i}().\n * @{{ */"
            );
        }
        for (k, it) in f.items.iter().enumerate() {
            let (n, m) = (it.name, it.mention);
            let doc = [
                format!("Calls n{m}() first."),
                format!("Brief. More on #n{m} and s{m}.\n * @deprecated Use n{m}()."),
                format!("@brief Uses M{m}.\n * @see n{m} s{m}::x{m}\n * @return T{m}"),
                format!("Text.\n *\n * # Heading {m}\n *\n * Under n{m}()."),
                format!("@todo Look at n{m}().\n * @param a from #E{m}"),
                format!("See @ref g{} and @ref s{m}.", m % 3),
                String::new(),
                format!("List:\n * - n{m}()\n * - `s{m}`"),
            ][it.style]
                .clone();
            if !doc.is_empty() {
                let _ = writeln!(t, "/** {doc} */");
            }
            let _ = match it.kind {
                0 => writeln!(t, "T{m} n{n}(T{i} a);"),
                1 => writeln!(
                    t,
                    "struct s{n} {{ int x{n}; /**< Like n{m}(). */ T{m} y; struct {{ int z; }} in; }};"
                ),
                2 => writeln!(t, "#define M{n}(a) n{m}(a)"),
                3 => writeln!(t, "enum e{n}_{i}_{k} {{ E{n}_{i}_{k} /**< See s{m}. */ }};"),
                4 => writeln!(t, "static int n{n}(struct s{m} *a) {{ return 0; }}"),
                5 => writeln!(t, "typedef struct s{m} t{n};"),
                6 => writeln!(t, "typedef struct u{n}_{i}_{k} {{ T{m} v; }} u{n}_{i}_{k};"),
                _ => writeln!(
                    t,
                    "#if FLAG\nint n{n}(void);\n#else\nint n{n}(long);\n#endif"
                ),
            };
        }
        if f.group.is_some() {
            t.push_str("/** @} */\n");
        }
        fs::write(
            dir.join("inc")
                .join(["a", "b"][f.dir])
                .join(format!("f{i}.h")),
            t,
        )
        .unwrap();
    }
}

fn walk(seed: u64, steps: usize) -> (usize, usize) {
    let mut r = Rng(seed);
    let (dir, fresh) = (temp("walk"), temp("fresh"));
    let mut l = Lib {
        files: (0..6).map(|_| Some(file(&mut r))).collect(),
        flag: false,
        extract_all: true,
    };
    let (mut compared, mut refused) = (0, 0);
    let mut log = Vec::new();
    for step in 0..steps {
        if step > 0 {
            log.push(edit(&mut l, &mut r));
        }
        for d in [&dir, &fresh] {
            write(&l, d);
            fs::create_dir_all(d.join("build")).unwrap();
        }
        let a = doxinc(&dir, &["Doxyfile"]);
        let _ = fs::remove_dir_all(fresh.join("build"));
        fs::create_dir(fresh.join("build")).unwrap();
        let b = doxinc(&fresh, &["Doxyfile"]);
        let err = String::from_utf8_lossy(&b.stderr).into_owned();
        assert_eq!(
            a.status.code(),
            b.status.code(),
            "seed {seed} step {step}: {log:?}\n{err}"
        );
        if !b.status.success() {
            // Two structs with one name are refused by both; nothing changed.
            assert!(
                err.contains("same output file"),
                "seed {seed} step {step}: {err}"
            );
            refused += 1;
            continue;
        }
        compared += 1;
        let what = format!("seed {seed} step {step}: {:?}", log.last());
        assert_same(
            &xml(&fresh.join("build/xml")),
            &without_tombstones(xml(&dir.join("build/xml"))),
            &what,
        );
        assert_eq!(a.stderr, b.stderr, "{what}: warnings differ");
    }
    (compared, refused)
}

#[test]
fn incremental_equals_clean_after_random_edits() {
    // `DOXINC_RANDOM_STEPS=60` was used once for a longer check.
    let steps = std::env::var("DOXINC_RANDOM_STEPS").map_or(30, |s| s.parse().unwrap());
    let runs: Vec<_> = (1..=8)
        .map(|s| std::thread::spawn(move || walk(0x9e37_79b9 * s, steps)))
        .collect();
    let mut total = (0, 0);
    for r in runs {
        let (c, f) = r.join().unwrap();
        total = (total.0 + c, total.1 + f);
    }
    assert!(total.0 >= 120, "only {total:?} steps were compared");
}
