"""Independent fixtures and result checks for the local document commands.

python3 scripts/verify-document-copy.py create <scratch directory>
Use the app to replace Draft with Final in a copy of each file.
python3 scripts/verify-document-copy.py check <scratch directory>
python3 scripts/verify-document-copy.py check-blank <new Word document>
"""

import argparse
import io
import sys
import zipfile
from pathlib import Path
from xml.etree import ElementTree as ET
from xml.sax.saxutils import escape


OO = "http://schemas.openxmlformats.org"
P = OO + "/presentationml/2006/main"
A = OO + "/drawingml/2006/main"
W = OO + "/wordprocessingml/2006/main"
R = OO + "/officeDocument/2006/relationships"
PKG = OO + "/package/2006"
MIME = "application/vnd.openxmlformats-officedocument."
WORD = "word/document.xml"
SLIDE = "ppt/slides/slide{}.xml"
NOTES = "ppt/notesSlides/notesSlide1.xml"
TYPES = "[Content_Types].xml"
ROOT = "_rels/.rels"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def rels(*links):
    entries = "".join(
        f'<Relationship Id="rId{i}" Type="{R}/{kind}" Target="{target}"/>'
        for i, (kind, target) in enumerate(links, 1)
    )
    return f'<Relationships xmlns="{PKG}/relationships">{entries}</Relationships>'


def manifest(parts):
    overrides = "".join(
        f'<Override PartName="/{path}" ContentType="{MIME}{kind}+xml"/>'
        for path, kind in parts.items()
    )
    return (f'<Types xmlns="{PKG}/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            f'{overrides}</Types>')


def memo():
    def run(text, style):
        return f'<w:r><w:rPr>{style}</w:rPr><w:t>{escape(text)}</w:t></w:r>'

    body = "".join(f"<w:p>{p}</w:p>" for p in [
        run("Draft memo", '<w:b/><w:sz w:val="36"/>'),
        run("Draft budget", '<w:color w:val="137965"/>'),
        run("Board packet • Dr", "<w:i/>") + run("aft", "<w:b/>"),
        run("Café & tea at 12:40", ""),
    ])
    return {
        TYPES: manifest({WORD: "wordprocessingml.document.main",
                         "word/styles.xml": "wordprocessingml.styles"}),
        ROOT: rels(("officeDocument", WORD)),
        WORD: f'<w:document xmlns:w="{W}"><w:body>{body}</w:body></w:document>',
        "word/_rels/document.xml.rels": rels(("styles", "styles.xml")),
        "word/styles.xml": (f'<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:default="1" '
                            'w:styleId="Normal"><w:name w:val="Normal"/></w:style></w:styles>'),
    }


def theme():
    keys = "dk1 lt1 dk2 lt2 accent1 accent2 accent3 accent4 accent5 accent6 hlink folHlink"
    colors = "173338 FFFFFF 24535C E4F4EF 137965 C96144 334F9D 657166 C79338 8455A1 224BAB 67306B"
    palette = "".join(f'<a:{k}><a:srgbClr val="{v}"/></a:{k}>'
                      for k, v in zip(keys.split(), colors.split()))
    font = '<a:latin typeface="Arial"/><a:ea typeface=""/><a:cs typeface=""/>'
    fill = '<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>'
    lines = "".join(f'<a:ln w="{w}">{fill}</a:ln>' for w in (9525, 19050, 28575))
    effects = "<a:effectStyle><a:effectLst/></a:effectStyle>" * 3
    return (f'<a:theme xmlns:a="{A}" name="Review"><a:themeElements>'
            f'<a:clrScheme name="Review">{palette}</a:clrScheme>'
            f'<a:fontScheme name="Review"><a:majorFont>{font}</a:majorFont>'
            f'<a:minorFont>{font}</a:minorFont></a:fontScheme>'
            f'<a:fmtScheme name="Review"><a:fillStyleLst>{fill * 3}</a:fillStyleLst>'
            f'<a:lnStyleLst>{lines}</a:lnStyleLst><a:effectStyleLst>{effects}</a:effectStyleLst>'
            f'<a:bgFillStyleLst>{fill * 3}</a:bgFillStyleLst></a:fmtScheme>'
            '</a:themeElements></a:theme>')


def shape(number, *texts, notes=False):
    placeholder = '<p:ph type="body" idx="1"/>' if notes else ""
    y = 4500000 if notes else (number - 1) * 1300000
    width = 5500000 if notes else 10200000
    size = 1600 if notes else (3600 if number == 2 else 2400)
    runs = "".join(
        f'<a:r><a:rPr sz="{size}" b="{int(number == 2)}" i="{i}">'
        '<a:solidFill><a:srgbClr val="173338"/></a:solidFill></a:rPr>'
        f'<a:t>{escape(text)}</a:t></a:r>' for i, text in enumerate(texts)
    )
    return (f'<p:sp><p:nvSpPr><p:cNvPr id="{number}" name="Text {number}"/>'
            f'<p:cNvSpPr txBox="1"/><p:nvPr>{placeholder}</p:nvPr></p:nvSpPr>'
            f'<p:spPr><a:xfrm><a:off x="750000" y="{y}"/><a:ext cx="{width}" cy="1100000"/>'
            '</a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/></p:spPr>'
            f'<p:txBody><a:bodyPr/><a:p>{runs}</a:p></p:txBody></p:sp>')


def deck():
    parts = {ROOT: rels(("officeDocument", "ppt/presentation.xml")),
             "ppt/theme/theme1.xml": theme()}
    types = {"ppt/theme/theme1.xml": "theme"}
    namespaces = f'xmlns:p="{P}" xmlns:a="{A}" xmlns:r="{R}"'
    colors = ('<p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" '
              'accent1="accent1" accent2="accent2" accent3="accent3" '
              'accent4="accent4" accent5="accent5" accent6="accent6" '
              'hlink="hlink" folHlink="folHlink"/>')

    def add(path, kind, root, content, links, attrs=""):
        folder, name = path.rsplit("/", 1)
        types[path] = "presentationml." + kind
        parts[path] = f'<p:{root} {namespaces}{attrs}>{content}</p:{root}>'
        parts[f"{folder}/_rels/{name}.rels"] = rels(*links)

    def tree(shapes=""):
        return ('<p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" name="Group"/>'
                '<p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>'
                f'{shapes}</p:spTree></p:cSld>')

    slides = [
        ("Quarterly review", ("Draft overview • Draft figures",)),
        ("Milestones", ("Schedule — Dr", "aft")),
        ("Open questions", ("Owners & delivery dates",)),
    ]
    ids = "".join(f'<p:sldId id="{255+i}" r:id="rId{i+2}"/>' for i in range(1, 4))
    add("ppt/presentation.xml", "presentation.main", "presentation",
        '<p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst>'
        '<p:notesMasterIdLst><p:notesMasterId r:id="rId2"/></p:notesMasterIdLst>'
        f'<p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/>'
        '<p:notesSz cx="6858000" cy="9144000"/>',
        [("slideMaster", "slideMasters/slideMaster1.xml"), ("notesMaster", "notesMasters/notesMaster1.xml")]
        + [("slide", f"slides/slide{i}.xml") for i in range(1, 4)])
    theme_link = ("theme", "../theme/theme1.xml")
    layout = ("slideLayout", "../slideLayouts/slideLayout1.xml")
    add("ppt/slideMasters/slideMaster1.xml", "slideMaster", "sldMaster", tree() + colors +
        '<p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst>',
        [layout, theme_link])
    add("ppt/slideLayouts/slideLayout1.xml", "slideLayout", "sldLayout", tree(),
        [("slideMaster", "../slideMasters/slideMaster1.xml")], ' type="blank" preserve="1"')
    add("ppt/notesMasters/notesMaster1.xml", "notesMaster", "notesMaster",
        tree(shape(2, notes=True)) + colors, [theme_link])
    add(NOTES, "notesSlide", "notes", tree(shape(2, "Draft stays in speaker notes.", notes=True)),
        [("notesMaster", "../notesMasters/notesMaster1.xml"), ("slide", "../slides/slide2.xml")])
    for i, (heading, body) in enumerate(slides, 1):
        links = [layout]
        if i == 2:
            links.append(("notesSlide", "../notesSlides/notesSlide1.xml"))
        add(SLIDE.format(i), "slide", "sld", tree(shape(2, heading) + shape(3, *body)), links)
    parts[TYPES] = manifest(types)
    return parts


def package(parts):
    # Fixed member order and timestamps. No scratch path or user information.
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w") as archive:
        for name, xml in sorted(parts.items()):
            entry = zipfile.ZipInfo(name)
            entry.create_system = 0
            archive.writestr(entry, xml.encode("utf-8"), compress_type=zipfile.ZIP_DEFLATED)
    return output.getvalue()


def read(path):
    require(not path.is_symlink() and path.is_file(), f"Missing regular file: {path.name}")
    with zipfile.ZipFile(path) as archive:
        entries = archive.infolist()
        require(len({e.filename.casefold() for e in entries}) == len(entries), "Duplicate ZIP member")
        require(not archive.comment and not any(e.comment for e in entries), "Unexpected ZIP comments")
        require(sum(e.file_size for e in entries) <= 2_000_000, "Unexpectedly large fixture")
        streams = {e.filename: archive.read(e) for e in entries}
    for data in streams.values():
        require(b"<!DOCTYPE" not in data, "Unexpected document type declaration")
        ET.fromstring(data)
    return streams


def paragraphs(root, ns):
    return ["".join(t.text or "" for t in p.iter(f"{{{ns}}}t"))
            for p in root.iter(f"{{{ns}}}p")]


def structure(node, ns):
    # The replacement may span a different number of characters per run.
    # Preserve the order, properties and attributes of every run and shape.
    text = "" if node.tag == f"{{{ns}}}t" else (node.text or "").strip()
    return (node.tag, node.attrib, text, (node.tail or "").strip(),
            [structure(child, ns) for child in node])


def verify(original, result, targets):
    require(original.keys() == result.keys(), "Missing or extra package part")
    for name, before in original.items():
        after = result[name]
        if name not in targets:
            require(before == after, f"Unrelated part changed: {name}")
            continue
        ns = W if name == WORD else A
        old, new = ET.fromstring(before), ET.fromstring(after)
        lines = paragraphs(old, ns)
        require(sum(t.count("Draft") for t in lines) == targets[name], f"Bad fixture: {name}")
        require(paragraphs(new, ns) == [t.replace("Draft", "Final") for t in lines],
                f"Wrong replacement or unrelated text changed: {name}")
        require(structure(old, ns) == structure(new, ns), f"Formatting or layout changed: {name}")
        # Both split words end their paragraph. The unchanged prefix must
        # retain its own style even if the editor redistributes "Final".
        for a, b in zip(old.iter(f"{{{ns}}}t"), new.iter(f"{{{ns}}}t")):
            text = a.text or ""
            if text.endswith(" Dr"):
                require((b.text or "").startswith(text[:-2]), f"Restyled prefix: {name}")
    return sum(targets.values())


def copies(directory, create):
    if create:
        directory.mkdir(parents=True, exist_ok=True)
    fixtures = [
        ("Deck.pptx", deck(), {SLIDE.format(1): 2, SLIDE.format(2): 1}),
        ("Memo.docx", memo(), {WORD: 3}),
    ]
    for name, parts, targets in fixtures:
        source = directory / name
        edited = source.with_name(source.stem + "-edited" + source.suffix)
        baseline = package(parts)
        if create:
            require(not edited.exists(), f"Stale result: {edited.name}")
            with source.open("xb") as file:
                file.write(baseline)
        require(source.read_bytes() == baseline, f"Original changed: {name}")
        original = read(source)
        if create:
            # Negative control: a mere copy must never pass as an edit.
            try:
                verify(original, original, targets)
            except ValueError as error:
                if not str(error).startswith("Wrong replacement"):
                    raise
            else:
                raise ValueError("Verifier accepted an unedited copy")
            print(f"{name}: {sum(targets.values())} matches, unedited copy rejected")
        else:
            count = verify(original, read(edited), targets)
            print(f"{edited.name}: {count} replacements, {len(original)-len(targets)} untouched parts")


def check_blank(path):
    parts = read(path)
    require(path.suffix.lower() == ".docx" and set(parts) == {TYPES, ROOT, WORD},
            "Expected the minimal Word package without metadata, macros or attachments")
    require(all(b"<!--" not in data for data in parts.values()), "Unexpected XML comments")
    types = ET.fromstring(parts[TYPES])
    expected = ET.fromstring(manifest({WORD: "wordprocessingml.document.main"}))
    require(types.tag == expected.tag and not types.attrib and len(types) == len(expected)
            and not "".join(types.itertext()).strip()
            and all(any(x.tag == y.tag and x.attrib == y.attrib and not len(x)
                        for x in types) for y in expected),
            "Invalid Word content types")
    root = ET.fromstring(parts[ROOT])
    expected = ET.fromstring(rels(("officeDocument", WORD)))
    require(root.tag == expected.tag and not root.attrib and len(root) == 1
            and not "".join(root.itertext()).strip() and not len(root[0])
            and root[0].tag == expected[0].tag and set(root[0].attrib) == {"Id", "Type", "Target"}
            and root[0].attrib.get("Type") == R + "/officeDocument"
            and root[0].attrib.get("Target") == WORD and root[0].attrib.get("Id"),
            "Invalid Word relationship")
    document = ET.fromstring(parts[WORD])
    w = "{" + W + "}"
    require(document.tag == w + "document" and len(document) == 1 and document[0].tag == w + "body",
            "Missing Word document body")
    body = document[0]
    require([e.tag for e in body] in ([w + "p"], [w + "p", w + "sectPr"])
            and len(body[0]) == 0 and not "".join(document.itertext()).strip(),
            "Expected one empty editable paragraph")
    require(not any(e.attrib for e in [document, body, *body]), "Unexpected document metadata")
    if len(body) == 2:
        require(all(e.tag in (w + "pgSz", w + "pgMar") and not len(e) for e in body[1]),
                "Unexpected section content")
    print("Blank Word document: 1 empty paragraph, 3 parts, 0 macros or metadata parts")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("operation", choices=("create", "check", "check-blank"))
    parser.add_argument("path", type=Path)
    args = parser.parse_args()
    try:
        if args.operation == "check-blank":
            check_blank(args.path)
        else:
            copies(args.path, args.operation == "create")
    except (OSError, ValueError, ET.ParseError, zipfile.BadZipFile, RuntimeError) as error:
        sys.exit(f"FAIL: {error}")


if __name__ == "__main__":
    main()
