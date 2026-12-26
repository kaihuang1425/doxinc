"""Swap only the Doxygen executable and compare everything a reader can see.

    .refs/venv/Scripts/python tools/compare.py
    .refs/venv/Scripts/python tools/compare.py --corpus libgit2

The first form uses fixtures/c99lib with warnings as errors. The second uses a
pinned header set with generated pages; stock Doxygen's own XML causes warnings
there, so the two sets of warnings are compared instead. Each engine starts from a clean copy of the project in the same directory, so the two
builds see the same paths.

Exit status 0 means every check passed. Differences are printed, never skipped.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

from lxml import etree, html

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))


def run(cmd, cwd, env=None):
    start = time.perf_counter()
    p = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
    return p, time.perf_counter() - start


def build(name, exe, project, work, strict):
    """Generate XML and HTML with one engine; return the folder that keeps both."""
    site = work / "site"
    if site.exists():
        shutil.rmtree(site)
    shutil.copytree(project, site, ignore=shutil.ignore_patterns("build", "html"))
    out = re.search(r"^OUTPUT_DIRECTORY\s*=\s*(\S+)", (site / "Doxyfile").read_text(encoding="utf-8"), re.M)
    if out:
        (site / out.group(1)).mkdir(parents=True, exist_ok=True)
    p, seconds = run([str(exe), "Doxyfile"], site)
    print(f"{name}: XML in {seconds:.2f} s, exit {p.returncode}")
    if p.returncode:
        sys.exit(f"{name} failed:\n{p.stdout}{p.stderr}")
    env = {k: v for k, v in os.environ.items() if k != "DOXINC_XML"}
    cmd = [sys.executable, "-I", "-m", "sphinx", "-q", "-b", "html", "-E", "docs", "html"]
    if strict:
        cmd[5:5] = ["-W", "--keep-going", "-n"]
    p, seconds = run(cmd, site, env)
    warnings = sorted(l.replace(str(site), "") for l in p.stderr.splitlines() if "WARNING" in l or "ERROR" in l)
    print(f"{name}: Sphinx in {seconds:.2f} s, exit {p.returncode}, {len(warnings)} warnings")
    if p.returncode:
        print(p.stderr[-3000:])
        sys.exit(f"Sphinx failed on the XML from {name}")
    kept = work / name
    if kept.exists():
        shutil.rmtree(kept)
    site.rename(kept)
    xml = kept / (out.group(1) if out else ".") / "xml"
    return xml, kept / "html", warnings


def text(node):
    return re.sub(r"\s+", " ", node.text_content()).strip()


def normal(path):
    """The page as a list of lines, without build dates and cache-busting."""
    tree = html.parse(str(path)).getroot()
    for n in tree.xpath("//script | //link[@rel='stylesheet'] | //*[contains(@class,'footer')]"):
        n.drop_tree()
    s = etree.tostring(tree, encoding="unicode", method="html")
    s = re.sub(r"\?v=[0-9a-f]+", "", s)
    # Browsers drop a space at the end of a block; Doxygen's XML has one there.
    s = re.sub(r"\s+(</(?:p|dd|dt|li|h\d)>)", r"\1", s)
    return [l.rstrip() for l in re.sub(r">\s*<", ">\n<", s).splitlines() if l.strip()]


def facts(root):
    """What readers rely on, by page: signatures, fields, targets and links."""
    out = {}
    ids = {}
    pages = {p.relative_to(root).as_posix(): p for p in sorted(root.rglob("*.html"))}
    trees = {n: html.parse(str(p)).getroot() for n, p in pages.items()}
    for n, t in trees.items():
        ids[n] = set(t.xpath("//@id"))
    for n, t in trees.items():
        links, broken = [], []
        for a in t.xpath("//a[@href]"):
            href = a.get("href")
            if re.match(r"[a-z]+:", href):
                links.append((href, text(a)))
                continue
            page, _, frag = href.partition("#")
            to = os.path.normpath(os.path.join(os.path.dirname(n), page)).replace("\\", "/") if page else n
            ok = to in ids and (not frag or frag in ids[to]) or (page and (root / to).exists() and not frag)
            links.append((f"{to}#{frag}", text(a)))
            if not ok:
                broken.append(href)
        out[n] = {
            "signatures": [(s.get("id") or "", text(s)) for s in t.xpath("//dt[contains(@class,'sig')]")],
            "fields": [(text(f), text(f.getnext())) for f in t.xpath("//dl[contains(@class,'field-list')]/dt") if f.getnext() is not None],
            "text": [text(p) for p in t.xpath("//dd//p | //section/p")],
            "targets": sorted(ids[n]),
            "links": links,
            "broken links": broken,
        }
    return out


def validate(xml, schemas):
    """Validate every file against the schemas stock Doxygen writes."""
    index = etree.XMLSchema(etree.parse(str(schemas / "index.xsd")))
    compound = etree.XMLSchema(etree.parse(str(schemas / "compound.xsd")))
    bad = []
    files = sorted(xml.glob("*.xml"))
    for f in files:
        if f.name == "Doxyfile.xml":
            continue
        tree = etree.parse(str(f))
        s = index if f.name == "index.xml" else compound
        if not s.validate(tree):
            bad.append((f.name, str(s.error_log.last_error)))
    return len(files), bad


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--refs", type=Path, default=ROOT / ".refs")
    ap.add_argument("--doxygen", type=Path, help="default: .refs/doxygen/doxygen.exe")
    ap.add_argument("--corpus", help="a name from corpora/corpora.json, or `generated`")
    ap.add_argument("--doxinc", type=Path, default=ROOT / "target/release" / ("doxinc.exe" if os.name == "nt" else "doxinc"))
    ap.add_argument("--project", type=Path, default=ROOT / "fixtures/c99lib")
    ap.add_argument("--work", type=Path, default=ROOT / ".work/compare")
    ap.add_argument("--json", type=Path)
    a = ap.parse_args()
    a.doxygen = a.doxygen or a.refs / "doxygen/doxygen.exe"
    a.work.mkdir(parents=True, exist_ok=True)
    if a.corpus:
        from bench import prepare

        a.project = a.work / f"source-{a.corpus}"
        shutil.rmtree(a.project, ignore_errors=True)
        prepare(a.corpus, a.project, a.refs, a.doxygen.resolve())
    engines = {"stock": a.doxygen.resolve(), "doxinc": a.doxinc.resolve()}
    res = {n: build(n, exe, a.project.resolve(), a.work.resolve(), a.corpus in (None, "generated")) for n, exe in engines.items()}
    (sx, sh, sw), (dx, dh, dw) = res["stock"], res["doxinc"]
    report = {}
    failed = []

    def check(name, ok, detail=""):
        print(f"{'ok  ' if ok else 'FAIL'} {name}{': ' + detail if detail else ''}")
        report[name] = {"ok": bool(ok), "detail": detail}
        if not ok:
            failed.append(name)

    names = [sorted(p.name for p in d.glob("*.xml") if p.name != "Doxyfile.xml") for d in (sx, dx)]
    check("same XML files", names[0] == names[1], f"{len(names[0])}")
    n, bad = validate(dx, sx)
    check("XML validates against the schemas of the reference", not bad, f"{n} files" if not bad else str(bad[:5]))
    truth = a.project / "truth.json"
    if truth.exists():
        p, _ = run([sys.executable, "-I", str(ROOT / "tools/check_truth.py"), str(dx), str(truth)], ROOT)
        check("hand-written truth table", p.returncode == 0, p.stdout.strip().splitlines()[-1] if p.stdout else p.stderr[-300:])

    a_, b_ = facts(sh), facts(dh)
    check("same pages", sorted(a_) == sorted(b_), f"{len(a_)} pages")
    for kind in ("signatures", "fields", "text", "targets", "links"):
        diff, total = [], 0
        for page in a_:
            x, y = a_[page][kind], b_.get(page, {}).get(kind, [])
            total += len(x)
            if x != y:
                diff += [(page, "only stock", i) for i in x if i not in y] + [(page, "only doxinc", i) for i in y if i not in x]
                if not diff:
                    diff.append((page, "order differs", ""))
        check(f"same {kind}", not diff, f"{total} compared" if not diff else f"{len(diff)} of {total} differ")
        for d in diff[:12]:
            print("      ", *d)
    # Links that the sources themselves get wrong are broken with both; they are
    # counted here and never hidden.
    broken = [{(p, l) for p, v in f.items() for l in v["broken links"]} for f in (a_, b_)]
    new = sorted(broken[1] - broken[0])
    check("no broken internal links that stock does not have", not new, f"{len(new)} only with doxinc {new[:5] or ''}; {len(broken[1] & broken[0])} broken with both; {len(broken[0] - broken[1])} only with stock")
    lost = {p: sorted(set(a_[p]["targets"]) - set(b_.get(p, {}).get("targets", []))) for p in a_}
    lost = {p: v for p, v in lost.items() if v}
    check("bookmarked URLs still work", not lost, f"{sum(len(v['targets']) for v in a_.values())} anchors" if not lost else str(lost)[:600])
    same = [p for p in a_ if p in b_ and normal(sh / p) == normal(dh / p)]
    check("normalised HTML is identical", len(same) == len(a_), f"{len(same)} of {len(a_)} pages")
    for p in sorted(set(a_) & set(b_) - set(same))[:5]:
        x, y = normal(sh / p), normal(dh / p)
        k = next((i for i, (u, v) in enumerate(zip(x, y)) if u != v), min(len(x), len(y)))
        print(f"       {p}:\n         stock : {''.join(x[k:k+1])[:300]}\n         doxinc: {''.join(y[k:k+1])[:300]}")
    only = [sorted(set(sw) - set(dw)), sorted(set(dw) - set(sw))]
    check("same Sphinx warnings", only == [[], []], f"{len(sw)} and {len(dw)}")
    for l in only[0][:4]:
        print("       only stock :", l[:260])
    for l in only[1][:4]:
        print("       only doxinc:", l[:260])
    if a.json:
        a.json.write_text(json.dumps(report, indent=1), encoding="utf-8")
    print(f"{len(failed)} of {len(report)} checks failed" if failed else f"all {len(report)} checks passed")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
