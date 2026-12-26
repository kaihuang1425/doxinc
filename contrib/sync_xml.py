"""Copy only the Doxygen XML files that changed, so Sphinx rebuilds fewer pages.

Doxygen rewrites every XML file on every run. Sphinx sees new timestamps and reads
every page again, even if one comment changed. Let Doxygen write to its own folder,
then copy the files whose bytes differ into the folder Breathe reads:

    doxygen Doxyfile                                    # OUTPUT_DIRECTORY = build/raw
    python contrib/sync_xml.py build/raw/xml build/xml  # breathe_projects -> build/xml
    sphinx-build docs build/html

Works with stock Doxygen. Use one Doxygen thread (the default): with several, the XML
can differ from run to run even if nothing was edited.

Files that Doxygen no longer writes are kept, because Breathe 5.1.0 stops the build
when one it has read before is missing. Delete the folder for a fresh start.
"""

import filecmp
import os
import shutil
import sys
from pathlib import Path


def sync(source, target):
    """Copy new and changed files. Returns how many were copied and how many exist."""
    target.mkdir(parents=True, exist_ok=True)
    files = sorted(p for p in source.iterdir() if p.is_file())
    if not (source / "index.xml").is_file():
        raise SystemExit(f"{source}: no index.xml here. Did Doxygen run with GENERATE_XML = YES?")
    changed = [p for p in files if not same(p, target / p.name)]
    # The index names every other file, so it goes last.
    for p in sorted(changed, key=lambda p: p.name == "index.xml"):
        part = target / (p.name + ".part")
        shutil.copyfile(p, part)
        os.replace(part, target / p.name)
    return len(changed), len(files)


def same(a, b):
    return b.is_file() and filecmp.cmp(a, b, shallow=False)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("usage: python sync_xml.py DOXYGEN_XML_DIR BREATHE_XML_DIR")
    copied, total = sync(Path(sys.argv[1]), Path(sys.argv[2]))
    print(f"{copied} of {total} XML files changed")
