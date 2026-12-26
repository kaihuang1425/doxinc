"""Time extraction and the whole Sphinx build for one header set.

    .refs/venv/Scripts/python tools/bench.py libgit2 --cycles 20 --site-cycles 20
    .refs/venv/Scripts/python tools/bench.py generated

Four ways to turn an edit into XML are compared:

  stock       Doxygen as the project runs it today; rewrites every XML file
  stock-sync  the same, then only files whose bytes changed are copied
  mt-sync     stock-sync with NUM_PROC_THREADS = 0 (all cores)
  doxinc      this project

Every one gets the same headers, the same XML-only settings and the same pages.
One process runs at a time, the order rotates, and each edit is undone by the
next cycle. Before each run the script waits for the machine to be idle. If other
programs still used more than 10% of the CPU during a run, that sample is marked
noisy, left out of the summary and taken again; all raw timings, noisy ones too,
go to the JSON file.

Every measured program is created in advance and paused, and its time runs from the
moment it is released. A virus scanner that holds up new programs therefore cannot
change the result. The time to create a program, normally about 0.02 s, is in none
of the numbers; the JSON file has it separately. The site times use
contrib/breathe_dependencies.py for all four, because without it Breathe leaves
pages out of date whichever tool wrote the XML. At the end each site is compared
with a clean build of the same sources; a difference is an error.
"""

import argparse
import ctypes
import filecmp
import itertools
import json
import math
import os
import platform
import re
import shutil
import statistics
import subprocess
import sys
import time
import xml.etree.ElementTree as ET
from collections import deque
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import psutil

ROOT = Path(__file__).resolve().parent.parent
REFS = ROOT / ".refs"
sys.path.insert(0, str(ROOT / "tools"))
from compare import normal  # noqa: E402

CREATE_SUSPENDED = 4
ARMS = ["stock", "stock-sync", "mt-sync", "doxinc"]


class Counters(ctypes.Structure):
    _fields_ = [("cb", ctypes.c_uint32), ("faults", ctypes.c_uint32)] + [
        (n, ctypes.c_size_t) for n in ("peak", "now", "a", "b", "c", "d", "page", "peak_page")
    ]


def peak_mb(p):
    """Peak working set of a finished process, from its still open handle."""
    if os.name != "nt":
        return None
    c = Counters()
    c.cb = ctypes.sizeof(c)
    f = ctypes.windll.kernel32.K32GetProcessMemoryInfo
    f.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_uint32]
    return round(c.peak / 2**20, 1) if f(int(p._handle), ctypes.byref(c), c.cb) else None


def cpu_seconds(p):
    """CPU time of a finished process, from its still open handle."""
    if os.name != "nt":
        return 0.0
    t = [ctypes.c_uint64() for _ in range(4)]
    f = ctypes.windll.kernel32.GetProcessTimes
    f.argtypes = [ctypes.c_void_p] + [ctypes.c_void_p] * 4
    f(int(p._handle), *(ctypes.byref(x) for x in t))
    return (t[2].value + t[3].value) / 1e7


class Quiet:
    """Wait for an idle machine, then measure what other programs used."""

    waited = 0.0
    noisy = 0.10

    def __enter__(self):
        begin = time.perf_counter()
        while time.perf_counter() - begin < 120:
            if self.noisy >= 1 or psutil.cpu_percent(0.15) < 100 * self.noisy * 0.8 and psutil.virtual_memory().available > 3 * 2**30:
                break
        Quiet.waited += time.perf_counter() - begin
        self.t, self.begin = psutil.cpu_times(), time.perf_counter()
        return self

    def __exit__(self, *_):
        self.seconds = time.perf_counter() - self.begin
        t = psutil.cpu_times()
        self.busy = sum(t[:2]) - sum(self.t[:2])

    def others(self, own):
        return round(max(0.0, self.busy - own) / (self.seconds * psutil.cpu_count()), 3)


class Paused:
    """Programs created in advance and paused, a few for each command."""

    pool = ThreadPoolExecutor(32)
    ready = {}
    created = []
    logs = itertools.count()

    @staticmethod
    def make(cmd, cwd):
        log = cwd / f"run-{next(Paused.logs)}.log"
        env = dict(os.environ)
        if cmd[0] == sys.executable != sys._base_executable:
            # The python.exe of a virtual environment starts a second program.
            # Start that one directly, as Python's multiprocessing does.
            cmd, env["__PYVENV_LAUNCHER__"] = [sys._base_executable, *cmd[1:]], sys.executable
        begin = time.perf_counter()
        with open(log, "wb") as f:
            p = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=f, stderr=subprocess.STDOUT, creationflags=CREATE_SUSPENDED)
        Paused.created.append(round(time.perf_counter() - begin, 3))
        return p, log

    @staticmethod
    def take(cmd, cwd, ahead):
        q = Paused.ready.setdefault((tuple(cmd), cwd), deque())
        while len(q) <= ahead:
            q.append(Paused.pool.submit(Paused.make, cmd, cwd))
        return q.popleft().result()

    @staticmethod
    def close():
        for q in Paused.ready.values():
            for f in q:
                f.result()[0].kill()
        Paused.ready.clear()


def timed(cmd, cwd, ahead=3):
    """Run a program: seconds, peak memory, CPU share of other programs, output."""
    p, log = Paused.take(cmd, cwd, ahead)
    process = psutil.Process(p.pid)
    with Quiet() as q:
        process.resume()
        p.wait()
    text = log.read_text(encoding="utf-8", errors="replace")
    log.unlink()
    if p.returncode:
        sys.exit(f"{cmd} failed in {cwd}:\n{text[-3000:]}")
    # Windows counts CPU time in steps of 1/64 s, too coarse for short runs.
    return q.seconds, peak_mb(p), q.others(cpu_seconds(p)) if q.seconds > 0.3 else 0.0, text


def sphinx(d, out="html", fresh=False):
    """Seconds, peak memory, the number of pages read and the CPU share of others."""
    cmd = [sys.executable, "-I", "-m", "sphinx", "-b", "html", *(["-E"] if fresh else []), "docs", out]
    seconds, mb, others, text = timed(cmd, d, 0 if fresh else 3)
    m = re.search(r"(\d+) added, (\d+) changed", text)
    return seconds, mb, int(m[1]) + int(m[2]) if m else 0, others


class Arm:
    def __init__(self, name, d, tools):
        self.name, self.d, self.tools = name, d, tools
        text = (d / "Doxyfile").read_text(encoding="utf-8")
        self.out = re.search(r"^OUTPUT_DIRECTORY\s*=\s*(\S+)", text, re.M)[1]
        if name.endswith("sync"):
            text += "\nOUTPUT_DIRECTORY = raw\n"
        if name == "mt-sync":
            text += "NUM_PROC_THREADS = 0\n"
        (d / "Doxyfile").write_text(text, encoding="utf-8", newline="\n")
        for o in (self.out, "raw"):
            (d / o).mkdir(exist_ok=True)

    def wipe(self):
        for o in (self.out, "raw"):
            shutil.rmtree(self.d / o, ignore_errors=True)
            (self.d / o).mkdir()

    def extract(self):
        exe = self.tools["doxinc" if self.name == "doxinc" else "doxygen"]
        seconds, mb, others, _ = timed([str(exe), "Doxyfile"], self.d)
        if self.name.endswith("sync"):
            begin = time.perf_counter()
            a, b = self.d / "raw/xml", self.d / self.out / "xml"
            b.mkdir(exist_ok=True)
            for f in os.scandir(a):
                to = b / f.name
                if not to.exists() or not filecmp.cmp(f.path, to, shallow=False):
                    shutil.copyfile(f.path, to)
            seconds += time.perf_counter() - begin
        return seconds, mb, others


def edit(d, e, on):
    p = d / e["path"]
    t = p.read_text(encoding="utf-8")
    if "append" in e:
        new = t + e["append"] if on else t.removesuffix(e["append"])
    else:
        a, b = (e["find"], e["with"]) if on else (e["with"], e["find"])
        new = t.replace(a, b)
    if new == t:
        sys.exit(f"edit {e['id']} did not apply to {p}")
    p.write_text(new, encoding="utf-8", newline="\n")
    for page, a, b in e.get("pages", []):
        q = d / page
        t = q.read_text(encoding="utf-8")
        q.write_text(t.replace(a, b) if on else t.replace(b, a), encoding="utf-8", newline="\n")


def make_pages(d, kind):
    """One page per group or header, listed from the reference's index."""
    docs = d / "docs"
    docs.mkdir()
    names = []
    for c in ET.parse(d / "out/xml/index.xml").getroot().findall("compound"):
        name = c.findtext("name")
        if (kind, c.get("kind")) == ("doxygengroup", "group"):
            body = f".. doxygengroup:: {name}\n   :content-only:\n   :members:\n   :undoc-members:\n"
        elif (kind, c.get("kind")) == ("doxygenfile", "file"):
            body = f".. doxygenfile:: {name}\n"
        else:
            continue
        page = re.sub(r"\W", "_", name)
        names.append(page)
        (docs / f"{page}.rst").write_text(f"{name}\n{'=' * len(name)}\n\n{body}", encoding="utf-8")
    toc = "".join(f"   {n}\n" for n in names)
    (docs / "index.rst").write_text(f"API\n===\n\n.. toctree::\n\n{toc}", encoding="utf-8")
    (docs / "conf.py").write_text(
        "from pathlib import Path\nproject = 'bench'\nextensions = ['breathe']\nhtml_theme = 'basic'\n"
        "breathe_projects = {'p': str(Path(__file__).resolve().parent.parent / 'out/xml')}\n"
        "breathe_default_project = 'p'\nbreathe_domain_by_extension = {'h': 'c'}\n",
        encoding="utf-8",
    )
    return len(names)


def prepare(corpus, source, refs, doxygen):
    """A folder with headers, Doxyfile and pages, and what corpora.json says about it."""
    spec = json.loads((ROOT / "corpora/corpora.json").read_text(encoding="utf-8"))
    if corpus == "generated":
        c = spec["generated"]
        cmd = [sys.executable, "-I", str(ROOT / "tools/gen_sdk.py"), *c["command"].split()[1:], "--out", str(source)]
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL)
        return c, source, len(list((source / "docs").glob("*.rst"))) - 1, source / "include"
    c = spec["corpora"][corpus]
    shutil.copytree(refs / "corpora" / corpus / c["headers"], source / "inc")
    shutil.copy(ROOT / "corpora" / corpus / "Doxyfile", source / "Doxyfile")
    (source / "out").mkdir()
    subprocess.run([str(doxygen), "Doxyfile"], cwd=source, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    pages = make_pages(source, c["pages"])
    shutil.rmtree(source / "out")
    return c, source, pages, source / "inc"


def html_of(d, name="html"):
    clean = lambda p: re.sub(r"\?v=[0-9a-f]+", "", p.read_text(encoding="utf-8"))
    return {p.relative_to(d / name).as_posix(): clean(p) for p in (d / name).rglob("*.html")}


def summary(v):
    s = sorted(v)
    out = {"n": len(s), "median": round(statistics.median(s), 4), "min": round(s[0], 4), "max": round(s[-1], 4)}
    if len(s) >= 20:
        out["p95"] = round(s[math.ceil(0.95 * len(s)) - 1], 4)
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("corpus")
    ap.add_argument("--cycles", type=int, default=20, help="edits per scenario, extraction only")
    ap.add_argument("--cold", type=int, default=5)
    ap.add_argument("--site-cycles", type=int, default=0, help="edits timed together with Sphinx")
    ap.add_argument("--site-edits", default="leaf-doc", help="comma-separated edit ids")
    ap.add_argument("--arms", default=",".join(ARMS))
    ap.add_argument("--no-extract", action="store_true", help="only the site timings")
    ap.add_argument("--doxygen", type=Path, default=REFS / "doxygen/doxygen.exe")
    ap.add_argument("--doxinc", type=Path, default=ROOT / "target/release" / ("doxinc.exe" if os.name == "nt" else "doxinc"))
    ap.add_argument("--refs", type=Path, default=REFS)
    ap.add_argument("--work", type=Path, default=ROOT / ".work/bench")
    ap.add_argument("--json", type=Path)
    ap.add_argument("--noise", type=float, default=0.10, help="largest CPU share of other programs in a valid sample")
    a = ap.parse_args()
    Quiet.noisy = a.noise
    tools = {"doxygen": a.doxygen.resolve(), "doxinc": a.doxinc.resolve()}
    base = a.work.resolve() / a.corpus
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)

    c, source, pages, headers = prepare(a.corpus, base / "source", a.refs, tools["doxygen"])
    conf = source / "docs/conf.py"
    conf.write_text(
        conf.read_text(encoding="utf-8") + f"\nimport sys\nsys.path.insert(0, {str(ROOT / 'contrib')!r})\nextensions.append('breathe_dependencies')\n",
        encoding="utf-8",
    )
    files = list(headers.rglob("*.h"))
    result = {
        "corpus": a.corpus,
        "headers": len(files),
        "lines": sum(p.read_bytes().count(b"\n") for p in files),
        "pages": pages,
        "machine": {
            "cpu": platform.processor(),
            "logical_cpus": psutil.cpu_count(),
            "cores": psutil.cpu_count(logical=False),
            "ram_gb": round(psutil.virtual_memory().total / 2**30, 1),
            "os": platform.platform(),
            "python": platform.python_version(),
        },
        "tools": {
            "doxygen": subprocess.run([str(tools["doxygen"]), "--version"], capture_output=True, text=True).stdout.strip(),
            "doxinc": subprocess.run([str(tools["doxinc"]), "--version"], capture_output=True, text=True).stdout.strip(),
        },
        "note": "Cold means no output and no doxinc cache; the operating system's file cache was warm throughout.",
        "extraction": {},
        "site": {},
    }
    arms = []
    for n in a.arms.split(","):
        shutil.copytree(source, base / n)
        arms.append(Arm(n, base / n, tools))

    def turns(i):
        return arms[i % len(arms) :] + arms[: i % len(arms)]

    raw = result["extraction"]

    def note(where, scenario, arm, seconds, mb, others, **more):
        r = where.setdefault(scenario, {}).setdefault(arm.name, {"seconds": [], "peak_mb": [], "others_cpu": []})
        r["seconds"].append(round(seconds, 4))
        r["peak_mb"].append(mb)
        r["others_cpu"].append(others)
        print(f"  {time.strftime('%H:%M:%S')} {scenario} {arm.name} {seconds:.3f} s, others {others:.0%}, waited {Quiet.waited:.0f} s", file=sys.stderr, flush=True)
        for k, v in more.items():
            r.setdefault(k, []).append(round(v, 4) if isinstance(v, float) else v)

    def cycles(where, scenario, n):
        """Count up until every arm has n quiet samples, at most 3 n cycles."""
        for i in range(3 * n):
            yield i
            by = where[scenario].values()
            if all(sum(x <= Quiet.noisy for x in r["others_cpu"]) >= n for r in by):
                return

    if not a.no_extract:
        for i in cycles(raw, "cold", a.cold):
            for arm in turns(i):
                arm.wipe()
                note(raw, "cold", arm, *arm.extract())
        for i in cycles(raw, "no-change", a.cycles):
            for arm in turns(i):
                note(raw, "no-change", arm, *arm.extract())
        for e in c["edits"]:
            for i in cycles(raw, e["id"], a.cycles):
                for arm in turns(i):
                    edit(arm.d, e, i % 2 == 0)
                    note(raw, e["id"], arm, *arm.extract())
            if i % 2 == 0:
                for arm in arms:
                    edit(arm.d, e, False)
                    arm.extract()

    failed = []
    if a.site_cycles:
        site = result["site"]

        def both(scenario, arm, fresh=False):
            x, _, o1 = arm.extract()
            s, mb, n, o2 = sphinx(arm.d, fresh=fresh)
            note(site, scenario, arm, x + s, mb, max(o1, o2), extraction=x, sphinx=s, pages_read=n)

        for arm in arms:
            arm.wipe()
            both("cold", arm, fresh=True)
        for i in cycles(site, "no-change", min(3, a.site_cycles)):
            for arm in turns(i):
                both("no-change", arm)
        for e in c["edits"]:
            if e["id"] not in a.site_edits.split(","):
                continue
            for i in cycles(site, e["id"], a.site_cycles):
                for arm in turns(i):
                    edit(arm.d, e, i % 2 == 0)
                    both(e["id"], arm)
            if i % 2:  # the check below must see an edited site
                for arm in arms:
                    edit(arm.d, e, True)
                    arm.extract()
                    sphinx(arm.d)
            pages_ = {}
            for arm in arms:
                sphinx(arm.d, "clean", fresh=True)
                got, want = html_of(arm.d), html_of(arm.d, "clean")
                stale = sorted(k for k in want if got.get(k) != want[k])
                if stale:
                    failed.append(f"{arm.name}: {e['id']} left {len(stale)} pages out of date: {stale[:5]}")
                pages_[arm.name] = {f.name: normal(f) for f in (arm.d / "clean").glob("*.html")}
                edit(arm.d, e, False)
                arm.extract()
                sphinx(arm.d)
            if "doxinc" in pages_ and len(pages_) > 1:
                ref = next(v for k, v in pages_.items() if k != "doxinc")
                differ = sorted(k for k in ref if pages_["doxinc"].get(k) != ref[k])
                result["site"][e["id"]]["pages_that_differ_from_stock"] = differ
    for where in ("extraction", "site"):
        for name, by in result[where].items():
            for arm, r in by.items():
                if isinstance(r, dict):
                    quiet = [x <= Quiet.noisy for x in r["others_cpu"]]
                    if not any(quiet):
                        quiet = [True] * len(quiet)
                        r["warning"] = "every sample was noisy"
                    pick = lambda v: [x for x, q in zip(v, quiet) if q]
                    r["summary"] = summary(pick(r["seconds"]))
                    r["summary"]["noisy_left_out"] = len(quiet) - sum(quiet)
                    for k in ("extraction", "sphinx"):
                        if k in r:
                            r["summary"][k] = summary(pick(r[k]))["median"]
    Paused.close()
    result["stale_pages"] = failed
    result["seconds_to_create_a_program"] = summary(Paused.created)
    result["seconds_waited_for_an_idle_machine"] = round(Quiet.waited, 1)

    print(f"{a.corpus}: {result['headers']} headers, {result['lines']} lines, {pages} pages")
    for where in ("extraction", "site"):
        for name, by in result[where].items():
            for arm, r in by.items():
                if not isinstance(r, dict):
                    print(f"{where:10} {name:16} pages whose HTML differs from stock: {len(r)}")
                    continue
                s = r["summary"]
                extra = f"  extraction {s['extraction']:.3f}  sphinx {s['sphinx']:.3f}  pages read {r['pages_read'][-1]}" if "sphinx" in s else ""
                p95 = f"  p95 {s['p95']:.3f}" if "p95" in s else ""
                print(f"{where:10} {name:16} {arm:11} median {s['median']:8.3f} s{p95}  max {s['max']:.3f}  n {s['n']} (+{s['noisy_left_out']} noisy)  peak {max(m or 0 for m in r['peak_mb']):.0f} MB{extra}{'  WARNING ' + r['warning'] if 'warning' in r else ''}")
    for f in failed:
        print("ERROR", f)
    if a.json:
        a.json.parent.mkdir(parents=True, exist_ok=True)
        a.json.write_text(json.dumps(result, indent=1), encoding="utf-8")
    return 1 if failed else 0


if __name__ == "__main__":
    if os.name != "nt":
        sys.exit("bench.py measures through Windows functions; it does not run elsewhere")
    try:
        code = main()
    finally:
        Paused.close()
    sys.exit(code)
