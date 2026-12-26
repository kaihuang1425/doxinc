"""Fetch the pinned reference tools and header sets into .refs/.

    python tools/bootstrap.py [--no-corpora]

Downloads Doxygen (checked by SHA-256), makes a virtual environment from
tools/requirements.txt and fetches the headers named in corpora/corpora.json by
commit. Nothing fetched is built or run except Doxygen itself. Doxygen is
only ever the reference to compare with; doxinc never calls it.
"""

import argparse
import hashlib
import json
import os
import subprocess
import sys
import urllib.request
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REFS = ROOT / ".refs"
DOXYGEN = {
    "url": "https://github.com/doxygen/doxygen/releases/download/Release_1_18_0/doxygen-1.18.0.windows.x64.bin.zip",
    "sha256": "e84f54cfd49ef06b0b16536056dbec0c496323de28abcce53a4269463de35eaf",
}


def doxygen():
    to = REFS / "doxygen"
    if (to / "doxygen.exe").exists():
        return print("doxygen: present")
    if os.name != "nt":
        return print("doxygen: this script pins the Windows build; install Doxygen 1.18.0 yourself and pass --doxygen")
    with urllib.request.urlopen(DOXYGEN["url"]) as r:
        data = r.read()
    got = hashlib.sha256(data).hexdigest()
    if got != DOXYGEN["sha256"]:
        sys.exit(f"doxygen: SHA-256 is {got}, expected {DOXYGEN['sha256']}")
    to.mkdir(parents=True)
    pack = to / "doxygen.zip"
    pack.write_bytes(data)
    with zipfile.ZipFile(pack) as z:
        z.extractall(to)
    print("doxygen: 1.18.0, checksum ok")


def venv():
    to = REFS / "venv"
    py = to / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    if not py.exists():
        subprocess.run([sys.executable, "-m", "venv", str(to)], check=True)
    subprocess.run([str(py), "-m", "pip", "install", "-q", "--disable-pip-version-check", "-r", str(ROOT / "tools/requirements.txt")], check=True)
    print("python packages: ok,", py)


def corpora():
    for name, c in json.loads((ROOT / "corpora/corpora.json").read_text(encoding="utf-8"))["corpora"].items():
        to = REFS / "corpora" / name
        if not (to / c["headers"]).exists():
            to.mkdir(parents=True, exist_ok=True)

            def git(*a):
                # These settings hold for this call only.
                set_ = ["core.hooksPath=", "core.autocrlf=false", "core.longpaths=true"]
                p = subprocess.run(["git", *(x for s in set_ for x in ("-c", s)), *a], cwd=to, capture_output=True, text=True)
                if p.returncode:
                    sys.exit(f"{name}: git {a[0]} failed: {p.stderr.strip()}")

            git("init")
            git("sparse-checkout", "set", "--no-cone", f"/{c['headers']}/", "/COPYING*", "/LICENSE*")
            git("fetch", "--depth", "1", "--filter=blob:none", c["url"], c["commit"])
            git("checkout", c["commit"])
        n = sum(1 for _ in (to / c["headers"]).rglob("*.h"))
        print(f"{name}: {c['tag']} {c['commit'][:12]}, {n} headers")


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--no-corpora", action="store_true")
    a = ap.parse_args()
    REFS.mkdir(exist_ok=True)
    doxygen()
    venv()
    if not a.no_corpora:
        corpora()
