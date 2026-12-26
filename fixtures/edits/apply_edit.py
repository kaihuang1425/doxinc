"""Apply one scenario from edits.json to a copy of fixtures/c99lib.

Usage: python -I apply_edit.py <copy of c99lib> <scenario id>

Edits the copy in place and prints each path it touched. Any mismatch is an
error, and nothing is written.
"""

import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent


def once(text, find, path, count=1):
    found = text.count(find)
    if found != count:
        raise SystemExit(f"{path}: expected {count} of {find!r}, found {found}")


def apply(root, scenario):
    """Return the new contents of every touched file, as bytes by relative path."""
    changed = {}

    def read(path):
        data = changed[path] if path in changed else (root / path).read_bytes()
        return data.decode("utf-8")

    for op in scenario["ops"]:
        kind, path = op["op"], op["path"]
        if kind == "add":
            if path in changed or (root / path).exists():
                raise SystemExit(f"{path}: already exists")
            changed[path] = (HERE / op["source"]).read_bytes()
            continue
        text = read(path)
        once(text, op["find"], path, op.get("count", 1))
        if kind == "replace":
            changed[path] = text.replace(op["find"], op["with"]).encode("utf-8")
        elif kind == "delete":
            changed[path] = text.replace(op["find"], "").encode("utf-8")
        elif kind == "move":
            target = read(op["to"])
            once(target, op["before"], op["to"])
            changed[path] = text.replace(op["find"], "").encode("utf-8")
            changed[op["to"]] = target.replace(op["before"], op["find"] + op["before"]).encode("utf-8")
        else:
            raise SystemExit(f"unknown operation {kind!r}")
    return changed


def main(argv):
    if len(argv) != 3:
        raise SystemExit(__doc__.strip())
    scenarios = {s["id"]: s for s in json.loads((HERE / "edits.json").read_text(encoding="utf-8"))["scenarios"]}
    if argv[2] not in scenarios:
        raise SystemExit(f"unknown scenario {argv[2]!r}; choose from {', '.join(scenarios)}")
    root = Path(argv[1])
    for path, data in apply(root, scenarios[argv[2]]).items():
        (root / path).write_bytes(data)
        print(path)


if __name__ == "__main__":
    main(sys.argv)
