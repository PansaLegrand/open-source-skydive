"""Independent logical readback of a synthetic presentation re-exported by Keynote.

Keynote renumbers relationships and shapes, changes auto-fit and chart
geometry, and rewrites plotted data as literals with a transposed workbook.
Check the actual slide graph, content and editable runs, not those defaults.
"""

import io
import posixpath
import re
import stat
import sys
import zipfile
from decimal import Decimal
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from manifest import manifest
from opc import A, C, LIMIT, MIME, OFFICE, P, R, RELS, RID, TYPES, X, Mismatch, expect, load, require, xml


def one(root, path, optional=False):
    matches = root.findall(path)
    if optional and not matches:
        return None
    require(len(matches) == 1)
    return matches[0]


def safe_files(raw):
    # Keynote writes a reserved local ZIP64 extra block, even for small
    # files. Use the ZIP reader's filename/CRC checks and never extract.
    require(22 <= len(raw) <= LIMIT and raw[:4] == b"PK\x03\x04" and raw[-22:-18] == b"PK\x05\x06")
    result = {}
    names = set()
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        entries = archive.infolist()
        require(0 < len(entries) <= 512 and sum(x.file_size for x in entries) <= LIMIT)
        for member in entries:
            name = member.filename
            require(name == member.orig_filename and name.lower() not in names)
            names.add(name.lower())
            require(re.fullmatch(r"[A-Za-z0-9_./\[\]-]+", name))
            require(all(part not in ("", ".", "..") for part in name.split("/")))
            require(stat.S_IFMT(member.external_attr >> 16) in (0, stat.S_IFREG))
            require(member.compress_type in (zipfile.ZIP_DEFLATED, zipfile.ZIP_STORED))
            require(not member.flag_bits & 1 and not member.comment)
            data = archive.read(member)
            require(len(data) == member.file_size)
            require(name.endswith((".rels", ".xml")) or re.fullmatch(r"ppt/embeddings/\w+\.xlsx", name))
            result[name] = data
    return result


class Graph:
    def __init__(self, raw):
        self.files = safe_files(raw)
        self.nodes = {k: xml(v) for k, v in self.files.items() if not k.endswith(".xlsx")}
        self.edges = {}
        self.used = set()
        self.consumed = set()
        self.types = {}
        defaults = {}
        types = self.nodes["[Content_Types].xml"]
        require(types.tag == TYPES + "Types")
        for item in types:
            mime = item.attrib["ContentType"]
            require("macro" not in mime.lower() and "vba" not in mime.lower())
            if item.tag == TYPES + "Default":
                ext = item.attrib["Extension"]
                require(ext not in defaults)
                defaults[ext] = mime
            else:
                require(item.tag == TYPES + "Override")
                path = item.attrib["PartName"]
                require(path.startswith("/") and path[1:] in self.files and path[1:] not in self.types)
                self.types[path[1:]] = mime
        for name, node in self.nodes.items():
            if name.endswith(".rels"):
                self.relations(name, node)
            else:
                require(node.tag != RELS + "Relationships")
        for name in self.files:
            self.types.setdefault(name, defaults.get(name.rsplit(".", 1)[-1]))
        # No orphan slides, charts, workbooks or extension payloads.
        reached = {""}
        todo = [""]
        while todo:
            owner = todo.pop()
            for _, target in self.edges.get(owner, {}).values():
                if target not in reached:
                    reached.add(target)
                    todo.append(target)
        require(reached - {""} == {name for name in self.files
                                   if not name.endswith(".rels") and name != "[Content_Types].xml"})

    def relations(self, name, root):
        folder, rel = posixpath.split(name)
        base, marker = posixpath.split(folder)
        owner = posixpath.join(base, rel[:-5])
        require(marker == "_rels" and (owner in self.nodes or name == "_rels/.rels"))
        require(root.tag == RELS + "Relationships" and owner not in self.edges)
        entries = self.edges[owner] = {}
        for edge in root:
            require(edge.tag == RELS + "Relationship" and not len(edge))
            rid, role, target = (edge.attrib[k] for k in ("Id", "Type", "Target"))
            require(rid and rid not in entries and edge.get("TargetMode", "Internal") == "Internal")
            require(re.fullmatch(r"[A-Za-z0-9_./-]+", target) and not target.startswith("//"))
            path = posixpath.normpath(posixpath.join(base, target)).lstrip("/")
            require(path in self.files and not path.endswith(".rels"))
            require(role == OFFICE + "package/2006/relationships/metadata/core-properties" or
                    role.startswith(R + "/") and role[len(R) + 1:] in {
                        "officeDocument", "extended-properties", "presProps", "viewProps", "commentAuthors",
                        "tableStyles", "slideMaster", "notesMaster", "theme", "slideLayout", "slide",
                        "chart", "package", "worksheet", "sharedStrings", "styles",
                    })
            entries[rid] = role, path

    def resolve(self, owner, role, mime, rid=None):
        choices = [(key, target) for key, (kind, target) in self.edges[owner].items()
                   if kind == R + "/" + role and (rid is None or key == rid)]
        require(len(choices) == 1)
        key, target = choices[0]
        require(target not in self.used)
        require(self.types[target] == MIME + mime)
        self.used.add(target)
        self.consumed.add((owner, key))
        return target

    def complete(self):
        for owner, edges in self.edges.items():
            for key, (kind, _) in edges.items():
                if kind.rsplit("/", 1)[-1] in ("officeDocument", "slide", "chart", "package", "worksheet", "sharedStrings"):
                    require((owner, key) in self.consumed)


def size_of(run, paragraph, body):
    # Resolve the effective size of this run. A single good inherited
    # value must not mask a later span carrying its own explicit size.
    props = one(paragraph, A + "pPr", True)
    level = int(props.get("lvl", "0")) if props is not None else 0
    require(0 <= level <= 8)
    for parent, path in (
        (run, A + "rPr"),
        (paragraph, A + "pPr/" + A + "defRPr"),
        (body, A + "lstStyle/" + A + f"lvl{level+1}pPr/" + A + "defRPr"),
        (body, A + "lstStyle/" + A + "defPPr/" + A + "defRPr"),
    ):
        style = one(parent, path, True)
        if style is not None and "sz" in style.attrib:
            return int(style.attrib["sz"])
    raise Mismatch()


def check_text(shape, expected):
    placeholder = one(shape, P + "nvSpPr/" + P + "nvPr/" + P + "ph", True)
    title = expected["kind"] == "title"
    expect(title == (placeholder is not None and placeholder.get("type") in ("title", "ctrTitle")))
    body = one(shape, P + "txBody")
    lines = []
    count = 0
    for paragraph in body.findall(A + "p"):
        spans = []
        for child in paragraph:
            if child.tag == A + "br":
                spans.append("\n")
            elif child.tag == A + "r":
                text = one(child, A + "t")
                require(not len(text))
                if title and text.text:
                    expect(size_of(child, paragraph, body) == expected["points"] * 100)
                spans.append(text.text or "")
                count += 1
            else:
                require(child.tag in (A + "pPr", A + "endParaRPr"))
        lines.append("".join(spans))
    require(count == len(list(shape.iter(A + "t"))))
    expect("\n".join(lines) == expected["text"])


def number(text):
    require(text and re.fullmatch(r"-?\d+(?:\.\d+)?", text))
    return Decimal(text)


def plotted(series, axis, kind, values):
    group = one(series, C + axis)
    require(len(group) == 1)
    cache = one(group, C + kind + "Lit")
    expect(int(one(cache, C + "ptCount").attrib["val"]) == len(values))
    points = cache.findall(C + "pt")
    expect(len(points) == len(values))
    for index, (pt, value) in enumerate(zip(points, values)):
        expect(int(pt.attrib["idx"]) == index)
        cell = one(pt, C + "v")
        require(not len(cell))
        expect((number(cell.text) if kind == "num" else cell.text) == value)


def check_workbook(raw, obj, series_name):
    book = Graph(raw)
    main = book.resolve("", "officeDocument", "spreadsheetml.sheet.main+xml")
    sheet = one(book.nodes[main], X + "sheets/" + X + "sheet")
    require(sheet.get("state", "visible") == "visible")
    target = book.resolve(main, "worksheet", "spreadsheetml.worksheet+xml", sheet.attrib[RID])
    shared = book.resolve(main, "sharedStrings", "spreadsheetml.sharedStrings+xml")
    strings = [one(item, X + "t").text for item in book.nodes[shared].findall(X + "si")]
    grid = one(book.nodes[target], X + "sheetData")
    require(len(grid) == 2 and grid.find(".//" + X + "f") is None)
    cells = {}
    for row in grid:
        require(row.tag == X + "row" and row.get("hidden", "0") in ("0", "false"))
        for cell in row:
            address = cell.attrib["r"]
            require(cell.tag == X + "c" and address not in cells and address[1:] == row.attrib["r"])
            value = one(cell, X + "v").text
            if cell.get("t") == "s":
                idx = int(value)
                require(0 <= idx < len(strings))
                cells[address] = strings[idx]
            else:
                require(cell.get("t", "n") == "n")
                cells[address] = number(value)
    expected = {"A2": series_name}
    for index, (label, amount) in enumerate(zip(obj["labels"], obj["values"])):
        column = chr(ord("B") + index)
        expected[column + "1"] = label
        expected[column + "2"] = amount
    expect(cells == expected)
    book.complete()


def check_chart(deck, slide, shape, obj):
    data = one(shape, A + "graphic/" + A + "graphicData")
    require(data.get("uri") == C[1:-1])
    target = deck.resolve(slide, "chart", "drawingml.chart+xml", one(data, C + "chart").attrib[RID])
    root = deck.nodes[target]
    require(root.tag == C + "chartSpace")
    bars = one(root, C + "chart/" + C + "plotArea/" + C + "barChart")
    expect(one(bars, C + "barDir").get("val") == "col")
    expect(one(bars, C + "grouping").get("val") == "clustered")
    series = one(bars, C + "ser")
    require(len(list(root.iter(C + "ser"))) == 1)
    plotted(series, "cat", "str", obj["labels"])
    plotted(series, "val", "num", obj["values"])
    link = one(root, C + "externalData")
    require(one(link, C + "autoUpdate").get("val") in ("0", "false"))
    book = deck.resolve(target, "package", "spreadsheetml.sheet", link.attrib[RID])
    require(re.fullmatch(r"ppt/embeddings/\w+\.xlsx", book))
    check_workbook(deck.files[book], obj, one(series, C + "tx/" + C + "v").text)


def verify(raw, pages):
    deck = Graph(raw)
    main = deck.resolve("", "officeDocument", "presentationml.presentation.main+xml")
    root = deck.nodes[main]
    require(root.tag == P + "presentation")
    slides = one(root, P + "sldIdLst")
    expect(len(slides) == len(pages))
    require(len({e.attrib["id"] for e in slides}) == len(slides))
    charts = []
    for entry, page in zip(slides, pages):
        require(entry.tag == P + "sldId")
        path = deck.resolve(main, "slide", "presentationml.slide+xml", entry.attrib[RID])
        slide = deck.nodes[path]
        require(slide.tag == P + "sld" and slide.get("show", "1") in ("1", "true"))
        shapes = list(one(slide, P + "cSld/" + P + "spTree"))
        require([e.tag for e in shapes[:2]] == [P + "nvGrpSpPr", P + "grpSpPr"])
        expected = page["objects"]
        expect(len(shapes) - 2 == len(expected))
        for shape, obj in zip(shapes[2:], expected):
            chart = obj["kind"] == "chart"
            expect(shape.tag == P + ("graphicFrame" if chart else "sp"))
            ident = one(shape, ".//" + P + "cNvPr")
            require(ident.get("hidden", "0") in ("0", "false"))
            expect(ident.get("name") == "Object " + str(obj["id"]))
            if chart:
                charts.append((path, shape, obj))
            else:
                check_text(shape, obj)
    for path, shape, obj in charts:
        check_chart(deck, path, shape, obj)
    deck.complete()


if __name__ == "__main__":
    try:
        require(len(sys.argv) == 2)
        verify(load(Path(sys.argv[1])), manifest(sys.stdin.buffer))
    except Mismatch:
        print("mismatch")
        sys.exit(2)
    except Exception:
        print("invalid")
        sys.exit(1)
    print("verified")
