"""Read-only presentation benchmark. Pass one PPTX path and the expected JSON state on stdin."""

import sys
from pathlib import Path

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parent))

from chart import chart_frame
from drawing import color, origin, template, text_shape
from manifest import HEIGHT, PIXEL, WIDTH, manifest
from opc import A, P, RID, Mismatch, Package, children, expect, leaf, load, require


def slide(pkg, name, page, layout, first):
    root = pkg.read(name, "presentationml.slide+xml", P + "sld")
    require(pkg.link(name, "slideLayout") == layout)
    common, mapping = children(root, P + "cSld", P + "clrMapOvr")
    master, = children(mapping, A + "masterClrMapping")
    leaf(master)
    background, tree = children(
        common, P + "bg", P + "spTree", attrs={"name": "Page " + str(page["id"])},
    )
    items = page["objects"]
    dark = first and all(item["kind"] != "chart" for item in items)
    style, = children(background, P + "bgPr")
    fill, effects = children(style, A + "solidFill", A + "effectLst")
    color(fill, page["ink"]["dark" if dark else "paper"])
    leaf(effects)

    # Checking the entire tree in order covers untouched bystanders and
    # prevents an image, extra overlay or hidden duplicate from passing.
    expect(len(tree) == len(items) + 2)
    tags = [P + ("graphicFrame" if item["kind"] == "chart" else "sp") for item in items]
    group, props, *objects = children(tree, P + "nvGrpSpPr", P + "grpSpPr", *tags)
    origin(group, props)
    for index, (shape, item) in enumerate(zip(objects, items)):
        if item["kind"] == "chart":
            names = {o["kind"]: o.get("text") for o in items}
            measure = names.get("caption", names["title"])
            chart_frame(pkg, name, shape, index, item, page["ink"], measure)
        else:
            text_shape(shape, index, item, dark, page["ink"])


def verify(raw, pages):
    pkg = Package(raw)
    main = pkg.link("", "officeDocument")
    require(main == "ppt/presentation.xml")
    root = pkg.read(main, "presentationml.presentation.main+xml", P + "presentation")
    masters, slides, size, notes = children(
        root, P + "sldMasterIdLst", P + "sldIdLst", P + "sldSz", P + "notesSz",
    )
    leaf(size, {"cx": str(WIDTH * PIXEL), "cy": str(HEIGHT * PIXEL), "type": "screen16x9"})
    leaf(notes, {"cx": "6858000", "cy": "9144000"})
    layout = template(pkg, main, masters)
    expect(len(slides) == len(pages))
    ids = children(slides, *([P + "sldId"] * len(pages)))
    for i, (entry, page) in enumerate(zip(ids, pages)):
        leaf(entry, {"id": str(i + 256), RID: "rId" + str(i + 2)})
        # Follow the actual relationship graph rather than the ZIP inventory.
        name = pkg.link(main, "slide", entry.attrib[RID])
        expect(name == f"ppt/slides/slide{i + 1}.xml")
        slide(pkg, name, page, layout, i == 0)
    pkg.finish()


if __name__ == "__main__":
    try:
        require(len(sys.argv) == 2)
        verify(load(Path(sys.argv[1])), manifest(sys.stdin.buffer))
    except Mismatch:
        print("mismatch")
        sys.exit(2)
    except Exception:
        # No private paths or document contents in diagnostic receipts.
        print("invalid")
        sys.exit(1)
    print("verified")
