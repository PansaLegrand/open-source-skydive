"""Run in-memory controls on a native re-export. Pass EDITED.pptx ORIGINAL.pptx.
The expected final state comes from the same stdin manifest as keynote.py.
"""

import copy
import json
import posixpath
import sys
from pathlib import Path
from xml.etree import ElementTree as ET

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from controls import edit, change
from keynote import Graph, one, verify
from manifest import manifest
from opc import A, C, P, R, RID, X, Invalid, Mismatch, load, require


def controls(raw, original, pages):
    verify(raw, pages)
    checked = []

    def reject(name, candidate, failure=Mismatch):
        try:
            verify(candidate, pages)
        except failure:
            checked.append(name)
            return
        raise Invalid()

    reject("no_op", original)
    graph = Graph(raw)
    main = graph.resolve("", "officeDocument", "presentationml.presentation.main+xml")
    records = one(graph.nodes[main], P + "sldIdLst")
    require(len(records) >= 2)
    first = graph.edges[main][records[0].attrib[RID]][1]
    title = next(o for o in pages[0]["objects"] if o["kind"] == "title")
    title_size = 100 * title["points"]
    body = ".//" + P + "sp/" + P + "txBody"
    text = body + "/" + A + "p/" + A + "r/" + A + "t"

    def wrong_text(node):
        node.text += " altered"

    def swap(nodes):
        a, b = nodes[:2]
        a.attrib[RID], b.attrib[RID] = b.attrib[RID], a.attrib[RID]

    reject("wrong_title", edit(raw, first, text, wrong_text))
    reject("wrong_order", edit(raw, main, P + "sldIdLst", swap))

    # The reader must respect run > paragraph > text-list style precedence.
    def split_title(para):
        run = one(para, A + "r")
        literal = one(run, A + "t")
        require(len(literal.text) > 1)
        tail = copy.deepcopy(run)
        one(tail, A + "t").text = literal.text[1:]
        literal.text = literal.text[:1]
        style = tail.find(A + "rPr")
        if style is None:
            style = ET.Element(A + "rPr")
            tail.insert(0, style)
        style.set("sz", str(title_size))
        para.insert(list(para).index(run) + 1, tail)

    paragraph = body + "/" + A + "p"
    split = edit(raw, first, paragraph, split_title)
    verify(split, pages)
    wrong_size = str(title_size + 100)
    reject("mixed_size", edit(split, first, paragraph + "/" + A + "r[2]/" + A + "rPr",
                              lambda style: style.set("sz", wrong_size)))

    def override(para):
        props = one(para, A + "pPr")
        style = props.find(A + "defRPr")
        if style is None:
            style = ET.SubElement(props, A + "defRPr")
        style.set("sz", wrong_size)

    reject("paragraph_size", edit(raw, first, paragraph, override))

    chart_paths = [path for edges in graph.edges.values() for kind, path in edges.values()
                   if kind == R + "/chart"]
    require(chart_paths)
    chart = chart_paths[0]
    number = ".//" + C + "numLit/" + C + "pt/" + C + "v"
    reject("chart_value", edit(raw, chart, number, lambda v: setattr(v, "text", v.text + "1")))
    label = ".//" + C + "strLit/" + C + "pt/" + C + "v"
    reject("chart_category", edit(raw, chart, label, wrong_text))

    sheet = graph.resolve(chart, "package", "spreadsheetml.sheet")
    book = Graph(graph.files[sheet])
    workbook = book.resolve("", "officeDocument", "spreadsheetml.sheet.main+xml")
    data = book.resolve(workbook, "worksheet", "spreadsheetml.worksheet+xml")
    value = ".//" + X + "c[@r='B2']/" + X + "v"
    reject("stale_workbook", change(raw, sheet,
                                    lambda embedded: edit(embedded, data, value,
                                                         lambda v: setattr(v, "text", v.text + "1"))))

    if len(chart_paths) > 1:
        other = graph.resolve(chart_paths[1], "package", "spreadsheetml.sheet")
        # Keep both workbooks reachable. Only the semantic association of
        # the data with the plotted series is changed.
        crossed = raw
        for owner, target in ((chart, other), (chart_paths[1], sheet)):
            base = posixpath.dirname(owner)
            rels = posixpath.join(base, "_rels", posixpath.basename(owner) + ".rels")
            crossed = edit(crossed, rels, "*", lambda e: e.set("Target", posixpath.relpath(target, base)))
        reject("wrong_chart_association", crossed)
    reject("external_relationship", edit(raw, "_rels/.rels", "*",
                                         lambda e: e.set("TargetMode", "External")), Invalid)
    return checked


if __name__ == "__main__":
    try:
        require(len(sys.argv) == 3)
        results = controls(load(Path(sys.argv[1])), load(Path(sys.argv[2])), manifest(sys.stdin.buffer))
    except Exception:
        print('{"ok":false}')
        sys.exit(1)
    print(json.dumps({"ok": True, "controls": results, "count": len(results)}, separators=(",", ":")))
