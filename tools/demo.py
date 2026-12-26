"""The whole idea in one run: swap the executable, edit one header, roll back.

    .refs/venv/Scripts/python tools/demo.py

Works on a copy of fixtures/c99lib in .work/demo. The Doxyfile, headers and pages
stay the same throughout; conf.py gains contrib/breathe_dependencies.py so that
Breathe also rebuilds pages that share an XML file. Clean builds treat warnings as
errors. When Sphinx 9.2.0 re-reads a page that uses `c:namespace-push`, it reports
the page's own declarations as duplicates, with stock Doxygen too; incremental
builds allow that one warning and no other. Exits with 1 if any check fails.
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

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "tools"))
from compare import facts, normal  # noqa: E402


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--doxygen", type=Path, default=ROOT / ".refs/doxygen/doxygen.exe")
    ap.add_argument("--doxinc", type=Path, default=ROOT / "target/release" / ("doxinc.exe" if os.name == "nt" else "doxinc"))
    ap.add_argument("--work", type=Path, default=ROOT / ".work/demo")
    a = ap.parse_args()
    site = a.work.resolve()
    shutil.rmtree(site, ignore_errors=True)
    shutil.copytree(ROOT / "fixtures/c99lib", site, ignore=shutil.ignore_patterns("build", "html"))
    (site / "build").mkdir()
    conf = site / "docs/conf.py"
    conf.write_text(
        conf.read_text(encoding="utf-8") + f"\nimport sys\nsys.path.insert(0, {str(ROOT / 'contrib')!r})\nextensions.append('breathe_dependencies')\n",
        encoding="utf-8",
    )
    bad = []

    def run(title, cmd):
        begin = time.perf_counter()
        p = subprocess.run([str(c) for c in cmd], cwd=site, capture_output=True, text=True, encoding="utf-8", errors="replace")
        print(f"{title}: {time.perf_counter() - begin:.2f} s")
        if p.returncode:
            sys.exit(p.stdout + p.stderr)
        return p.stdout, p.stderr

    def sphinx(title, out="html"):
        strict = ["-E", "-W", "--keep-going"] if out == "clean" else []
        t, err = run(title, [sys.executable, "-I", "-m", "sphinx", "--no-color", "-b", "html", "-n", *strict, "docs", out])
        m = re.search(r"(\d+) added, (\d+) changed", t)
        warnings = [l for l in err.splitlines() if "WARNING" in l]
        known = [l for l in warnings if re.search(r"Duplicate C declaration, also defined at (\w+):", l) and "files.rst" in l]
        print(f"   pages read: {int(m[1]) + int(m[2])}" + (f"; {len(known)} known Sphinx duplicate warnings" if known else ""))
        if len(known) != len(warnings):
            sys.exit(err)

    def check(title, ok):
        print(f"   {'ok  ' if ok else 'FAIL'} {title}")
        if not ok:
            bad.append(title)

    def pages(name):
        return {p.name: normal(p) for p in sorted((site / name).glob("*.html"))}

    def links(name):
        return [l for f in facts(site / name).values() for l in f["links"]]

    print("\n1. The site as it is today")
    run("stock Doxygen", [a.doxygen.resolve(), "Doxyfile"])
    sphinx("Sphinx")
    before, urls = pages("html"), {(n, i) for n, f in facts(site / "html").items() for i in f["targets"]}

    print("\n2. Swap the executable; nothing else changes")
    run("doxinc", [a.doxinc.resolve(), "Doxyfile"])
    sphinx("Sphinx")
    sphinx("Sphinx, clean build for comparison", "clean")
    check("every page is the same as with stock Doxygen", pages("clean") == before == pages("html"))

    print("\n3. Edit one header: `RL_INDEX_T` becomes unsigned long in rl_core.h")
    subprocess.run([sys.executable, "-I", str(ROOT / "fixtures/edits/apply_edit.py"), str(site), "included-macro-change"], check=True, stdout=subprocess.DEVNULL)
    print(run("doxinc --explain", [a.doxinc.resolve(), "--explain", "Doxyfile"])[0].rstrip())
    report = json.loads((site / "build/.doxinc/last-run.json").read_text(encoding="utf-8"))
    print("   affected files:", ", ".join(report["affected"]))
    sphinx("Sphinx")
    sphinx("Sphinx, clean build for comparison", "clean")
    check("the updated site equals a clean build", pages("html") == pages("clean"))
    now = facts(site / "html")
    check(f"all {len(links('html'))} links on the site resolve", not any(f["broken links"] for f in now.values()))
    check("rl_buffer.h, which was not edited, shows the new type", any("unsigned long" in s for _, s in now["buffer.html"]["signatures"]))
    gone = urls - {(n, i) for n, f in now.items() for i in f["targets"]}
    print(f"   {len(gone)} of {len(urls)} bookmarked anchors moved: Doxygen's ids depend on the declaration's type")

    print("\n4. Nothing changed")
    print(run("doxinc --explain", [a.doxinc.resolve(), "--explain", "Doxyfile"])[0].rstrip())

    print("\n5. Roll back: run stock Doxygen in the same folder")
    run("stock Doxygen", [a.doxygen.resolve(), "Doxyfile"])
    sphinx("Sphinx")
    check("the site is the same as with doxinc", pages("html") == pages("clean"))
    check("and the moved anchors are the same with stock Doxygen", urls - {(n, i) for n, f in facts(site / "html").items() for i in f["targets"]} == gone)

    print(f"\n{'All checks passed.' if not bad else 'FAILED: ' + '; '.join(bad)}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
