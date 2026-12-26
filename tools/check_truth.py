"""Check a directory of Doxygen-format XML against a hand-written truth file.

Usage: python -I tools/check_truth.py <xml_dir> <truth.json>

Prints one line per failure and exits 1, or prints a summary and exits 0.
Exit code 2 means the inputs could not be read.
"""

import json
import re
import sys
from pathlib import Path

from lxml import etree

MEMBER_KINDS = {"define": "macro", "enum": "enum", "typedef": "typedef", "function": "function", "variable": "variable"}
COMPOUND_KINDS = {"struct", "union", "file", "group", "dir", "page"}
C_TOKEN = re.compile(r"[A-Za-z_]\w*|\d\w*|\.\.\.|<<|>>|\S")
# Parts of a description that are not prose.
NOT_PROSE = {"parameterlist", "simplesect", "xrefsect"}
# Written next to the compounds by Doxygen, but not listed in index.xml.
SIDE_FILES = {"index.xml", "Doxyfile.xml"}


class Checker:
    def __init__(self, xml_dir, truth):
        self.dir = Path(xml_dir)
        self.truth = truth
        self.failures = []
        self.ids = {}  # id -> {kind, name, file, node, compound}
        self.compounds = {}  # id -> compounddef node
        self.trees = {}  # file name -> root

    def fail(self, where, message):
        self.failures.append(squash(f"{where}: {message}"))  # one line each

    def same(self, where, field, expected, got):
        if expected != got:
            self.fail(where, f"{field}: expected {expected!r}, got {got!r}")

    # Loading

    def load(self):
        index = self.parse("index.xml")
        if index is None:
            return False
        for compound in index.iter("compound"):
            refid = compound.get("refid")
            root = self.parse(f"{refid}.xml")
            if root is None:
                continue
            found = [c for c in root.iter("compounddef") if c.get("id") == refid]
            if len(found) != 1:
                self.fail(f"{refid}.xml", f"expected one compounddef with id {refid!r}, got {len(found)}")
                continue
            self.add_compound(found[0])
        on_disk = {p.name for p in self.dir.glob("*.xml")}
        for name in sorted(on_disk - SIDE_FILES - set(self.trees)):
            self.fail(name, "file is not listed in index.xml (stale?)")
        self.check_index(index)
        return True

    def parse(self, name):
        path = self.dir / name
        try:
            root = etree.fromstring(path.read_bytes(), etree.XMLParser(resolve_entities=False, no_network=True))
        except OSError:
            self.fail(name, "file is missing or unreadable")
            return None
        except etree.XMLSyntaxError as error:
            self.fail(name, f"not well-formed XML: {error}")
            return None
        self.trees[name] = root
        return root

    def add_id(self, id_, **info):
        if not id_:
            self.fail(info["name"], "definition has no id")
        elif id_ in self.ids:
            self.fail(info["name"], f"id {id_!r} is already used by {self.ids[id_]['name']!r}")
        else:
            self.ids[id_] = info

    def add_compound(self, node):
        id_, kind = node.get("id"), node.get("kind")
        name = text(node.find("compoundname"))
        self.compounds[id_] = node
        self.add_id(id_, kind=kind, name=name, file=location(node)[0], node=node, compound=id_)
        for member in node.iter("memberdef"):
            mkind = MEMBER_KINDS.get(member.get("kind"), member.get("kind"))
            file = location(member)[0]
            self.add_id(member.get("id"), kind=mkind, name=text(member.find("name")), file=file, node=member, compound=id_)
            for value in member.iter("enumvalue"):
                self.add_id(value.get("id"), kind="enumvalue", name=text(value.find("name")), file=file, node=value, compound=id_)

    # Whole-directory checks

    def check_index(self, index):
        listed = set()
        for entry in index.iter("compound", "member"):
            refid, name = entry.get("refid"), text(entry.find("name"))
            kind = MEMBER_KINDS.get(entry.get("kind"), entry.get("kind"))
            listed.add(refid)
            target = self.ids.get(refid)
            if target is None:
                self.fail("index.xml", f"{kind} {name!r} has refid {refid!r}, which no file defines")
            elif (target["kind"], target["name"]) != (kind, name):
                self.fail("index.xml", f"{refid!r} is {kind} {name!r} here but {target['kind']} {target['name']!r} in its own file")
        for id_, info in self.ids.items():
            if id_ not in listed:
                self.fail("index.xml", f"{info['kind']} {info['name']!r} ({id_}) is not listed")

    def check_refids(self):
        for name, root in self.trees.items():
            if name == "index.xml":
                continue  # check_index covers it
            for node in root.iter(etree.Element):
                refid = node.get("refid")
                if refid is None:
                    continue
                if node.tag == "childnode":  # numbered inside its own graph
                    graph = node.getparent().getparent()
                    if refid not in {n.get("id") for n in graph.iter("node")}:
                        self.fail(name, f"graph node {refid!r} does not exist")
                    continue
                target = self.ids.get(refid)
                if target is None:
                    self.fail(name, f"<{node.tag}> {text(node)!r} points to {refid!r}, which does not exist")
                    continue
                kindref = node.get("kindref")
                if kindref and (kindref == "compound") != (refid in self.compounds):
                    self.fail(name, f"<{node.tag}> {text(node)!r} has kindref {kindref!r} but points to a {target['kind']}")

    def check_forbidden(self):
        for entry in self.truth["must_not_appear"]:
            for id_, info in self.ids.items():
                if info["name"] == entry["name"]:
                    self.fail(entry["name"], f"must not appear, but {id_!r} defines it. {entry['reason']}")

    def check_complete(self):
        expected = {(s["kind"], s["name"], s["file"]) for s in self.truth["symbols"]}
        for info in self.ids.values():
            if info["kind"] not in ("enumvalue", "variable", "file", "group", "dir"):
                key = (info["kind"], info["name"], info["file"])
                if key not in expected:
                    self.fail(info["name"], f"unexpected {info['kind']} in {info['file']}")
        for kind, plural in (("file", "files"), ("group", "groups")):
            names = {entry["name"] for entry in self.truth[plural]}
            for info in self.ids.values():
                if info["kind"] == kind and info["name"] not in names:
                    self.fail(info["name"], f"unexpected {kind}")

    # Symbols

    def find(self, where, kind, name, file=None):
        found = [i for i in self.ids.values() if i["kind"] == kind and i["name"] == name and (file is None or i["file"] == file)]
        if len(found) == 1:
            return found[0]
        elsewhere = sorted({str(i["file"]) for i in self.ids.values() if i["kind"] == kind and i["name"] == name})
        self.fail(where, f"expected one {kind} in {file}, got {len(found)}; that name is defined in {elsewhere}")
        return None

    def check_refs(self, where, expected, node):
        got = set()
        for ref in node.iter("ref"):
            target = self.ids.get(ref.get("refid"))
            if target is None:
                continue  # check_refids reports it
            tags = {a.tag for a in ref.iterancestors()}
            section = "doc" if tags & {"briefdescription", "detaileddescription"} else "type"
            got.add((section, target["kind"], target["name"]))
        want = {(r["where"], r["kind"], r["name"]) for r in expected}
        for section, kind, name in sorted(want - got):
            self.fail(where, f"missing {section} link to {kind} {name!r}")
        for section, kind, name in sorted(got - want):
            self.fail(where, f"unexpected {section} link to {kind} {name!r}")

    def check_prose(self, where, truth, node):
        self.same(where, "brief", truth["brief"], prose(node.find("briefdescription")))
        self.same(where, "detail", truth["detail"], prose(node.find("detaileddescription")))

    def check_symbol(self, truth):
        kind, name = truth["kind"], truth["name"]
        where = f"{truth['file']}:{truth['line']} {kind} {name}"
        info = self.find(where, kind, name, truth["file"])
        if info is None:
            return
        node = info["node"]
        self.same(where, "line", truth["line"], location(node)[1])
        self.check_prose(where, truth, node)
        self.check_refs(where, truth["refs"], node)
        self.check_membership(where, truth, node.get("id"))
        if kind == "struct":
            self.check_struct(where, truth, node)
            return
        if kind == "enum":
            self.check_enum(where, truth, node)
            return
        self.same(where, "signature", tokens(truth["signature"]), tokens(signature(kind, node)))
        if kind == "macro":
            self.same(where, "expansion", tokens(truth["expansion"]), tokens(text(node.find("initializer"))))
        if kind == "function":
            self.same(where, "static", truth["static"], node.get("static") == "yes")
            self.same(where, "inline", truth["inline"], node.get("inline") == "yes")
        self.check_params(where, kind, truth, node)
        self.same(where, "returns", truth["returns"], section(node, "return"))
        see = section(node, "see")
        self.same(where, "see", truth.get("see", []), see.split(", ") if see else [])

    def check_params(self, where, kind, truth, node):
        if kind != "typedef":  # a typedef keeps its parameters in argsstring, which the signature covers
            got = []
            for param in node.findall("param"):
                type_ = param.find("type")
                name = param.find("defname") if kind == "macro" else param.find("declname")
                got.append((text(name), None if type_ is None else tokens(text(type_))))
            want = [(p["name"], None if p["type"] is None else tokens(p["type"])) for p in truth["params"]]
            self.same(where, "parameters", want, [] if got == [("", "void")] else got)
        got = []
        for item in node.iterfind("detaileddescription//parameterlist[@kind='param']/parameteritem"):
            for name in item.iterfind("parameternamelist/parametername"):
                got.append((text(name), name.get("direction"), squash("".join(item.find("parameterdescription").itertext()))))
        want = [(p["name"], p["direction"], p["description"]) for p in truth["params"] if p["description"] is not None]
        self.same(where, "parameter docs", want, got)

    def check_enum(self, where, truth, node):
        values = node.findall("enumvalue")
        self.same(where, "values", [v["name"] for v in truth["values"]], [text(v.find("name")) for v in values])
        by_name = {text(v.find("name")): v for v in values}
        for value in truth["values"]:
            got = by_name.get(value["name"])
            if got is None:
                continue  # the list above reports it
            inner = f"{where} {value['name']}"
            initializer = got.find("initializer")
            self.same(inner, "initializer", value["initializer"], None if initializer is None else text(initializer).lstrip("= "))
            self.check_prose(inner, value, got)

    def check_struct(self, where, truth, node):
        members = list(node.iter("memberdef"))
        self.same(where, "members", [m["name"] for m in truth["members"]], [text(m.find("name")) for m in members])
        by_name = {text(m.find("name")): m for m in members}
        for member in truth["members"]:
            got = by_name.get(member["name"])
            if got is None:
                continue  # the list above reports it
            inner = f"{where} {member['name']}"
            self.same(inner, "location", (truth["file"], member["line"]), location(got))
            self.same(inner, "type", tokens(member["type"]), tokens(text(got.find("type"))))
            self.same(inner, "array", tokens(member["array"]), tokens(text(got.find("argsstring"))))
            self.check_prose(inner, member, got)

    def check_membership(self, where, truth, id_):
        """The symbol is listed by its file and by its group, and by no other group."""
        for cid, compound in self.compounds.items():
            kind = compound.get("kind")
            if kind not in ("file", "group"):
                continue
            listed = {n.get("id") or n.get("refid") for n in compound.iter("memberdef", "member", "innerclass")}
            name = text(compound.find("compoundname"))
            expected = location(compound)[0] == truth["file"] if kind == "file" else name == truth["group"]
            if expected and id_ not in listed:
                self.fail(where, f"not listed in {kind} {name}")
            if not expected and id_ in listed:
                self.fail(where, f"wrongly listed in {kind} {name}")
        if truth["group"] and not any(i["kind"] == "group" and i["name"] == truth["group"] for i in self.ids.values()):
            self.fail(where, f"group {truth['group']} does not exist")

    def check_compounds(self):
        for truth in self.truth["files"]:
            where = f"file {truth['path']}"
            info = self.find(where, "file", truth["name"], truth["path"])
            if info is None:
                continue
            self.check_prose(where, truth, info["node"])
            self.same(where, "includes", truth["includes"], [text(i) for i in info["node"].findall("includes")])
            self.check_own_refs(where, truth["refs"], info["node"])
        for truth in self.truth["groups"]:
            where = f"group {truth['name']}"
            info = self.find(where, "group", truth["name"])
            if info is None:
                continue
            self.same(where, "title", truth["title"], text(info["node"].find("title")))
            self.check_prose(where, truth, info["node"])
            self.check_own_refs(where, truth["refs"], info["node"])

    def check_own_refs(self, where, expected, node):
        """Links in the compound's own description, not those of its members."""
        own = etree.Element("own")
        for tag in ("briefdescription", "detaileddescription"):
            if node.find(tag) is not None:
                own.append(etree.fromstring(etree.tostring(node.find(tag), with_tail=False)))
        self.check_refs(where, expected, own)

    def run(self):
        if self.load():
            self.check_refids()
            self.check_forbidden()
            self.check_complete()
            self.check_compounds()
            for symbol in self.truth["symbols"]:
                self.check_symbol(symbol)
        return self.failures


def squash(value):
    return re.sub(r"[ \t\r\n]+", " ", value).strip(" ")


def text(node):
    return "" if node is None else squash("".join(node.itertext()))


def tokens(value):
    return " ".join(C_TOKEN.findall(value))


def location(node):
    found = node.find("location")
    if found is None:
        return None, None
    line = found.get("line")
    return found.get("file"), int(line) if line else None


def prose(description):
    """Text of a description, without parameters, return values and so on."""
    if description is None:
        return None
    parts = []

    def walk(node):
        parts.append(node.text or "")
        for child in node:
            if child.tag not in NOT_PROSE:
                walk(child)
            parts.append(child.tail or "")

    walk(description)
    return squash("".join(parts))


def section(node, kind):
    found = node.findall(f"detaileddescription//simplesect[@kind='{kind}']")
    return " ".join(text(f) for f in found) if found else None


def signature(kind, node):
    """Rebuild the C declaration from the parts of a memberdef."""
    name, type_, args = text(node.find("name")), text(node.find("type")), text(node.find("argsstring"))
    if kind == "macro":
        params = node.findall("param")
        return name + (f"({', '.join(text(p.find('defname')) for p in params)})" if params else "")
    static = "static " if kind == "function" and node.get("static") == "yes" else ""
    if type_.endswith("(*)"):  # a function pointer: the name goes inside the parentheses
        return f"typedef {type_[:-1]}{name}){args}"
    if type_.endswith("(*"):  # the same, as written by Doxygen releases that keep ')' in argsstring
        return f"typedef {type_}{name}{args}"
    return f"{'typedef ' if kind == 'typedef' else ''}{static}{type_} {name}{args}"


def main(argv):
    if len(argv) != 3:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8")
    try:
        truth = json.loads(Path(argv[2]).read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        print(f"cannot read {argv[2]}: {error}", file=sys.stderr)
        return 2
    if not Path(argv[1]).is_dir():
        print(f"not a directory: {argv[1]}", file=sys.stderr)
        return 2
    failures = Checker(argv[1], truth).run()
    for line in failures:
        print(line)
    if failures:
        print(f"{len(failures)} failures", file=sys.stderr)
        return 1
    print(f"ok: {len(truth['symbols'])} symbols, {len(truth['files'])} files, {len(truth['groups'])} groups")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
