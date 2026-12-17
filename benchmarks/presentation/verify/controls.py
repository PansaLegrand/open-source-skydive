"""Negative controls for a multi-page synthetic sample containing a chart.

The optional second path is a known, unedited PPTX from the initial state.
All corruptions are in memory. No presentation or manifest is written.
"""

import copy
import io
import json
import sys
import zipfile
from pathlib import Path
from xml.etree import ElementTree as ET

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from check import verify
from manifest import PIXEL, manifest
from opc import A, C, P, X, Invalid, Mismatch, load, require, xml


def change(raw, target, mutate):
    buffer = io.BytesIO()
    replaced = False
    with zipfile.ZipFile(io.BytesIO(raw)) as original, zipfile.ZipFile(buffer, "w") as out:
        for item in original.infolist():
            data = original.read(item)
            if item.filename == target:
                changed = mutate(data)
                require(data != changed)
                data = changed
                replaced = True
            out.writestr(item, data)
    require(replaced)
    return buffer.getvalue()


def edit(raw, target, selector, mutate):
    def patch(data):
        root = xml(data)
        node = root.find(selector)
        require(node is not None)
        mutate(node)
        return ET.tostring(root, encoding="utf-8")
    return change(raw, target, patch)


def first_part(raw, prefix, suffix, tag=None):
    with zipfile.ZipFile(io.BytesIO(raw)) as package:
        for name in package.namelist():
            if name.startswith(prefix) and name.endswith(suffix):
                if tag is None or xml(package.read(name)).find(".//" + tag) is not None:
                    return name
    raise Invalid()


def add_one(node):
    node.text = str(int(node.text) + 1)


def orphan(raw):
    buffer = io.BytesIO(raw)
    with zipfile.ZipFile(buffer, "a") as out:
        out.writestr("ppt/notesSlides/unreferenced.xml", "<extra/>")
    return buffer.getvalue()


def controls(raw, pages, initial=None):
    verify(raw, pages)
    require(len(pages) >= 2)
    results = []

    def reject(case, candidate, expected=pages, failure=Mismatch):
        # A parser exception or a missing member never receives credit
        # for a valid file containing the wrong edit.
        try:
            verify(candidate, expected)
        except failure:
            results.append(case)
        else:
            raise Invalid()

    if initial is not None:
        reject("no_op", initial)
    else:
        # Leave the real deck alone and require one additional title edit.
        edited = copy.deepcopy(pages)
        title = next(item for item in edited[0]["objects"] if item["kind"] == "title")
        title["text"] += " changed"
        reject("no_op", raw, edited)

    first, other = "ppt/slides/slide1.xml", "ppt/slides/slide2.xml"
    order = P + "sldIdLst"
    def swap_pages(node):
        node[0], node[1] = node[1], node[0]
    reject("wrong_slide", edit(raw, "ppt/presentation.xml", order, swap_pages))
    reject("wrong_size", edit(raw, first, ".//" + A + "rPr",
                              lambda node: node.set("sz", str(int(node.attrib["sz"]) + 100))))
    reject("wrong_color", edit(raw, first, ".//" + A + "rPr/" + A + "solidFill/" + A + "srgbClr",
                               lambda node: node.set("val", "FF00FF")))
    reject("wrong_title_role", edit(raw, first, ".//" + P + "ph",
                                    lambda node: node.set("type", "body")))
    reject("bystander", edit(raw, other, ".//" + A + "t",
                             lambda node: setattr(node, "text", (node.text or "") + " extra")))
    reject("duplicate_shape", edit(raw, first, ".//" + P + "spTree",
                                   lambda node: node.append(copy.deepcopy(node[-1]))))
    frame = first_part(raw, "ppt/slides/slide", ".xml", P + "graphicFrame")
    offset = ".//" + P + "graphicFrame/" + P + "xfrm/" + A + "off"
    reject("chart_shift", edit(raw, frame, offset,
                               lambda node: node.set("x", str(int(node.attrib["x"]) + PIXEL))))
    chart = first_part(raw, "ppt/charts/chart", ".xml")
    reject("chart_cache", edit(raw, chart, ".//" + C + "numCache/" + C + "pt/" + C + "v", add_one))
    reject("chart_formula", edit(raw, chart, ".//" + C + "numRef/" + C + "f",
                                 lambda node: setattr(node, "text", "Data!$C$2:$C$3")))
    workbook = first_part(raw, "ppt/embeddings/", ".xlsx")
    sheet = "xl/worksheets/sheet1.xml"
    cell = ".//" + X + "c[@r='B2']"
    reject("worksheet_value", change(raw, workbook,
                                     lambda book: edit(book, sheet, cell + "/" + X + "v", add_one)))
    label = ".//" + X + "c[@r='A2']/" + X + "is/" + X + "t"
    reject("worksheet_label", change(raw, workbook,
                                     lambda book: edit(book, sheet, label,
                                                       lambda node: setattr(node, "text", node.text + " changed"))))
    reject("worksheet_formula", change(raw, workbook,
                                       lambda book: edit(book, sheet, cell,
                                                         lambda node: ET.SubElement(node, X + "f"))), failure=Invalid)
    reject("external_relationship", edit(raw, "_rels/.rels", "*",
                                         lambda node: node.set("TargetMode", "External")), failure=Invalid)
    reject("hidden_shape", edit(raw, first, ".//" + P + "nvSpPr/" + P + "cNvPr",
                                lambda node: node.set("hidden", "1")), failure=Invalid)
    reject("orphan_part", orphan(raw), failure=Invalid)
    reject("malformed_export", raw[:-1], failure=Invalid)
    return results


if __name__ == "__main__":
    try:
        require(len(sys.argv) in (2, 3))
        names = controls(load(Path(sys.argv[1])), manifest(sys.stdin.buffer),
                         load(Path(sys.argv[2])) if len(sys.argv) == 3 else None)
    except Exception:
        print('{"ok":false}')
        sys.exit(1)
    print(json.dumps({"ok": True, "controls": names, "count": len(names)}, separators=(",", ":")))
