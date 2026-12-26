"""Compare two Doxygen XML directories after normalisation.

Usage: python -I compare_xml.py STOCK_XML DOXINC_XML [--show N] [--json FILE]

Normalised: white space, attribute order, include graphs, the copied Doxyfile,
the position of collected-page entries, and syntax colours in code listings.
Never normalised: ids, names, links, text, parameters, sections, order,
line numbers, group membership or missing symbols. Exit code 1 if anything
differs. Locations that differ only in the column are counted separately: stock
reports shifted columns for members of a struct written on one line.
"""

import argparse
import collections
import json
import pathlib
import re
import sys

from lxml import etree

SKIP_FILES = {"Doxyfile.xml"}
GRAPHS = ("incdepgraph", "invincdepgraph", "inheritancegraph", "collaborationgraph")
INLINE = {
    "ref", "computeroutput", "emphasis", "bold", "ulink", "strike", "subscript", "superscript",
    "underline", "small", "ndash", "mdash", "linebreak", "anchor", "sp", "highlight",
}


def flat(node):
    """Text with inline markup as one string, so spaces compare sensibly."""
    out = [node.text or ""]
    for kid in node:
        if not isinstance(kid.tag, str):
            continue
        if kid.tag == "sp":
            out.append(" ")
        elif kid.tag == "highlight":
            out.append(flat(kid))
        elif kid.tag in INLINE:
            attrs = " ".join(f"{k}={v}" for k, v in sorted(kid.attrib.items()))
            out.append(f"\u27e8{kid.tag} {attrs}\u27e9{flat(kid)}\u27e8/{kid.tag}\u27e9")
        else:
            attrs = " ".join(f"{k}={v}" for k, v in sorted(kid.attrib.items()))
            out.append(f"\n\u27e8{kid.tag} {attrs}\u27e9{flat(kid)}\u27e8/{kid.tag}\u27e9\n")
        out.append(kid.tail or "")
    return "".join(out)


def text(node):
    s = re.sub(r"\s+", " ", flat(node)).strip()
    # A space next to a block boundary has no meaning.
    s = re.sub(r"\s*(\u27e8/?[a-z]+list\w* ?[^\u27e9]*\u27e9)\s*", r"\1", s)
    s = re.sub(
        r"\s*(\u27e8/?(?:para|listitem|simplesect|parameter\w*|xref\w*|programlisting|codeline|"
        r"verbatim|blockquote|title|variablelist|varlistentry|term|hruler)(?: [^\u27e9]*)?\u27e9)\s*",
        r"\1",
        s,
    )
    return s


def facts(root):
    """(path, value) pairs for one document, keyed by member id."""
    out = collections.OrderedDict()

    def put(key, value):
        n = 1
        k = key
        while k in out:
            n += 1
            k = f"{key}#{n}"
        out[k] = value

    if root.tag == "doxygenindex":
        for c in root:
            put(f"index/{c.get('refid')}", (c.get("kind"), c.findtext("name")))
            for m in c.findall("member"):
                put(f"index/{c.get('refid')}/{m.get('refid')}", (m.get("kind"), m.findtext("name")))
        put("index/order", [c.get("refid") for c in root])
        return out
    for c in root:
        cid = c.get("id")
        put(f"{cid}", dict(c.attrib))
        sections = []
        for kid in c:
            if kid.tag in GRAPHS:
                continue
            if kid.tag == "sectiondef":
                kind = kid.get("kind")
                where = f"{cid}/section-{kind}"
                if kid.findtext("header"):
                    where += f"[{kid.findtext('header')}]"
                sections.append(where)
                order = []
                for m in kid:
                    if m.tag in ("memberdef", "member"):
                        key = m.get("id") or m.get("refid")
                        order.append(key)
                        put(f"{cid}/{key}/in", (kind, m.tag, sorted(m.attrib.items())))
                        params = []
                        for p in m:
                            if p.tag == "param":
                                params.append(text(p))
                            elif p.tag == "enumvalue":
                                put(f"{cid}/{key}/value/{p.get('id')}", text(p))
                            else:
                                loc = sorted(p.attrib.items()) if p.attrib else None
                                put(f"{cid}/{key}/{p.tag}", (text(p), loc))
                        if params:
                            put(f"{cid}/{key}/params", params)
                    else:
                        put(f"{where}/{m.tag}", text(m))
                put(f"{where}/order", order)
            else:
                put(f"{cid}/{kid.tag}", (text(kid), sorted(kid.attrib.items())))
        put(f"{cid}/sections", sections)
    return out


def no_column(value):
    return value[0], [kv for kv in value[1] or [] if "column" not in kv[0]]


def names(root):
    return {m.get("id"): m.findtext("name") for m in root.iter("memberdef")}


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    ap = argparse.ArgumentParser()
    ap.add_argument("stock", type=pathlib.Path)
    ap.add_argument("doxinc", type=pathlib.Path)
    ap.add_argument("--show", type=int, default=20)
    ap.add_argument("--each", type=int, default=3, help="examples per kind of difference")
    ap.add_argument("--json", type=pathlib.Path)
    a = ap.parse_args()
    parser = etree.XMLParser(resolve_entities=False, no_network=True, huge_tree=True)

    def load(d):
        docs = {}
        for p in d.glob("*.xml"):
            if p.name in SKIP_FILES:
                continue
            root = etree.parse(str(p), parser).getroot()
            if root.tag == "doxygen" and len(root) == 0:
                continue  # retired by doxinc: no content left
            docs[p.name] = root
        return docs

    left, right = load(a.stock), load(a.doxinc)
    diffs = []
    same = columns = 0
    for f in sorted(set(left) | set(right)):
        if f not in right:
            diffs.append((f, "file", "only in stock", ""))
            continue
        if f not in left:
            diffs.append((f, "file", "", "only in doxinc"))
            continue
        x, y = facts(left[f]), facts(right[f])
        label = {**names(left[f]), **names(right[f])}
        for k in list(x) + [k for k in y if k not in x]:
            if x.get(k) == y.get(k):
                same += 1
                continue
            if k.endswith("/location") and k in x and k in y and no_column(x[k]) == no_column(y[k]):
                columns += 1
                continue
            shown = k
            for i, n in label.items():
                shown = shown.replace(i, n or "?")
            diffs.append((f, shown, x.get(k), y.get(k)))
    kinds = collections.Counter(re.sub(r"#\d+$", "", d[1]).rsplit("/", 1)[-1] for d in diffs)
    print(f"files: {len(left)} stock, {len(right)} doxinc; equal facts: {same}; different: {len(diffs)}; column only: {columns}")
    for k, n in kinds.most_common(12):
        print(f"  {n:5} {k}")
    # A few of each kind say more than the first N of one file.
    per = collections.Counter()
    shown = 0
    for f, k, l, r in diffs:
        kind = re.sub(r"#\d+$", "", k).rsplit("/", 1)[-1]
        per[kind] += 1
        if per[kind] > a.each or shown >= a.show:
            continue
        shown += 1
        l, r = str(l), str(r)
        at = next((i for i, (p, q) in enumerate(zip(l, r)) if p != q), min(len(l), len(r)))
        lo = max(0, at - 60)
        print(f"\n{f} :: {k}\n  stock : …{l[lo:lo + 330]}\n  doxinc: …{r[lo:lo + 330]}")
    if a.json:
        a.json.write_text(json.dumps({"equal": same, "column_only": columns, "different": diffs}, indent=1, default=str), "utf-8")
    return 1 if diffs else 0


if __name__ == "__main__":
    sys.exit(main())
