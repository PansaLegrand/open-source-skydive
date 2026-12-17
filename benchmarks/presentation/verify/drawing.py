"""Walk the editable DrawingML objects, including the inherited template."""

from manifest import PIXEL, scaled
from opc import A, P, RID, children, expect, leaf, literal, require

# The test exporter has one fixed editorial theme and two slide palettes.
# Check even objects outside the edited region against the intended style.
COLORS = {
    "title": ("dark", "light"),
    "body": ("body", "subtitle"),
    "caption": ("caption", "bright"),
}
ALIGN = {"left": "l", "center": "ctr", "right": "r"}


def origin(nonvisual, group):
    ident, flags, props = children(nonvisual, P + "cNvPr", P + "cNvGrpSpPr", P + "nvPr")
    leaf(ident, {"id": "1", "name": ""})
    leaf(flags)
    leaf(props)
    transform, = children(group, A + "xfrm")
    off, ext, child_off, child_ext = children(transform, A + "off", A + "ext", A + "chOff", A + "chExt")
    for node in (off, child_off):
        leaf(node, {"x": "0", "y": "0"})
    for node in (ext, child_ext):
        leaf(node, {"cx": "0", "cy": "0"})


def geometry(transform, obj):
    offset, size = children(transform, A + "off", A + "ext")
    leaf(offset, {"x": scaled(obj["x"], PIXEL), "y": scaled(obj["y"], PIXEL)})
    leaf(size, {"cx": scaled(obj["width"], PIXEL), "cy": scaled(obj["height"], PIXEL)})


def color(fill, rgb):
    value, = children(fill, A + "srgbClr")
    leaf(value, {"val": rgb})


def shape_name(tag, index, obj):
    leaf(tag, {"name": "Object " + str(obj["id"]), "id": str(index + 2)})


def title_placeholder(props):
    ph, = children(props, P + "ph")
    leaf(ph, {"type": "title", "idx": "0"})


def rectangle(geom):
    adjustments, = children(geom, A + "avLst", attrs={"prst": "rect"})
    leaf(adjustments)


def text_shape(shape, index, obj, dark, palette):
    metadata, props, text = children(shape, P + "nvSpPr", P + "spPr", P + "txBody")
    ident, box, placeholder = children(metadata, P + "cNvPr", P + "cNvSpPr", P + "nvPr")
    shape_name(ident, index, obj)
    leaf(box, {"txBox": "1"})
    if obj["kind"] == "title":
        title_placeholder(placeholder)
    else:
        leaf(placeholder)
    transform, geom, fill, stroke = children(props, A + "xfrm", A + "prstGeom", A + "noFill", A + "ln")
    geometry(transform, obj)
    rectangle(geom)
    leaf(fill)
    no_fill, = children(stroke, A + "noFill")
    leaf(no_fill)

    lines = obj["text"].split("\n")
    expect(len(text) == 2 + len(lines))
    frame, style, *paragraphs = children(text, A + "bodyPr", A + "lstStyle", *([A + "p"] * len(lines)))
    no_fit, = children(frame, A + "noAutofit", attrs={
        "wrap": "square", "anchor": "t", "lIns": "0", "rIns": "0", "tIns": "0", "bIns": "0",
    })
    leaf(no_fit)
    leaf(style)
    size = scaled(obj["points"], 100)
    rgb = obj.get("color", palette[COLORS[obj["kind"]][dark]]).lstrip("#").upper()
    bold = obj.get("bold", obj["kind"] == "title")
    for line, paragraph in zip(lines, paragraphs):
        alignment, run, end = children(paragraph, A + "pPr", A + "r", A + "endParaRPr")
        bullet, = children(alignment, A + "buNone", attrs={
            "algn": ALIGN[obj.get("align", "left")], "marL": "0", "indent": "0",
        })
        leaf(bullet)
        run_style, plain = children(run, A + "rPr", A + "t")
        attrs = {"lang": "en-US", "sz": size, "b": "1" if bold else "0"}
        if "i" in run_style.attrib or obj.get("italic"):
            attrs["i"] = "1" if obj.get("italic") else "0"
        ink, face = children(run_style, A + "solidFill", A + "latin", attrs=attrs)
        color(ink, rgb)
        leaf(face, {"typeface": obj.get("font", "Arial")})
        literal(plain, line)
        leaf(end, {"lang": "en-US", "sz": size})


def template_tree(tree):
    group, props, title = children(tree, P + "nvGrpSpPr", P + "grpSpPr", P + "sp")
    origin(group, props)
    meta, style, text = children(title, P + "nvSpPr", P + "spPr", P + "txBody")
    ident, flags, ph = children(meta, P + "cNvPr", P + "cNvSpPr", P + "nvPr")
    leaf(ident, {"id": "2", "name": "Title"})
    leaf(flags)
    title_placeholder(ph)
    transform, geom = children(style, A + "xfrm", A + "prstGeom")
    geometry(transform, {"x": 76, "y": 100, "width": 1128, "height": 100})
    rectangle(geom)
    for child in children(text, A + "bodyPr", A + "lstStyle", A + "p"):
        leaf(child)


def theme(root):
    parts, = children(root, A + "themeElements", attrs={"name": "Harbor"})
    colors, fonts, formats = children(parts, A + "clrScheme", A + "fontScheme", A + "fmtScheme")
    palette = {
        "dk1": "0B3534", "lt1": "FFFFFF", "dk2": "244742", "lt2": "F9F8F2",
        "accent1": "087A62", "accent2": "4D7E90", "accent3": "E8965D", "accent4": "94BFB4",
        "accent5": "814D57", "accent6": "857B5C", "hlink": "087A62", "folHlink": "814D57",
    }
    entries = children(colors, *(A + slot for slot in palette), attrs={"name": "Harbor"})
    for entry, rgb in zip(entries, palette.values()):
        color(entry, rgb)
    for font in children(fonts, A + "majorFont", A + "minorFont", attrs={"name": "Editorial"}):
        latin, ea, cs = children(font, A + "latin", A + "ea", A + "cs")
        leaf(latin, {"typeface": "Arial"})
        leaf(ea, {"typeface": ""})
        leaf(cs, {"typeface": ""})
    fills, lines, effects, backgrounds = children(
        formats, A + "fillStyleLst", A + "lnStyleLst", A + "effectStyleLst", A + "bgFillStyleLst",
        attrs={"name": "Flat"},
    )
    def solid(fill):
        scheme, = children(fill, A + "schemeClr")
        leaf(scheme, {"val": "phClr"})
    for group in (fills, backgrounds):
        for fill in children(group, *([A + "solidFill"] * 3)):
            solid(fill)
    for line in children(lines, *([A + "ln"] * 3)):
        fill, dash = children(line, A + "solidFill", A + "prstDash", attrs={"w": "12700"})
        solid(fill)
        leaf(dash, {"val": "solid"})
    for effect in children(effects, *([A + "effectStyle"] * 3)):
        empty, = children(effect, A + "effectLst")
        leaf(empty)


def template(package, main, masters):
    master_id, = children(masters, P + "sldMasterId")
    leaf(master_id, {"id": "2147483648", RID: "rId1"})
    master = package.link(main, "slideMaster", master_id.attrib[RID])
    require(master == "ppt/slideMasters/slideMaster1.xml")
    root = package.read(master, "presentationml.slideMaster+xml", P + "sldMaster")
    common, mapping, layouts, styles = children(
        root, P + "cSld", P + "clrMap", P + "sldLayoutIdLst", P + "txStyles",
    )
    tree, = children(common, P + "spTree")
    template_tree(tree)
    colors = {k: k for k in ["accent1", "accent2", "accent3", "accent4", "accent5", "accent6", "hlink", "folHlink"]}
    colors.update(bg1="lt1", tx1="dk1", bg2="lt2", tx2="dk2")
    leaf(mapping, colors)
    for style in children(styles, P + "titleStyle", P + "bodyStyle", P + "otherStyle"):
        leaf(style)
    layout_id, = children(layouts, P + "sldLayoutId")
    leaf(layout_id, {"id": "2147483649", RID: "rId1"})
    layout = package.link(master, "slideLayout", layout_id.attrib[RID])
    require(layout == "ppt/slideLayouts/slideLayout1.xml")
    root = package.read(layout, "presentationml.slideLayout+xml", P + "sldLayout")
    common, override = children(root, P + "cSld", P + "clrMapOvr", attrs={"type": "titleOnly", "preserve": "1"})
    tree, = children(common, P + "spTree", attrs={"name": "Editorial"})
    template_tree(tree)
    empty, = children(override, A + "masterClrMapping")
    leaf(empty)
    require(package.link(layout, "slideMaster") == master)
    theme_path = package.link(master, "theme")
    require(theme_path == "ppt/theme/theme1.xml")
    theme(package.read(theme_path, "theme+xml", A + "theme"))
    return layout
