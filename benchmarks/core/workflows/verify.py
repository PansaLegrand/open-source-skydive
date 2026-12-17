"""Reopen a native, newly authored Skydive DOCX and check the reviewed draft.

The caller supplies the expected title and text as a UTF-8 JSON object on
stdin. Neither a document path nor the draft belongs in a failure message.
"""

import io
import json
import stat
import sys
import zipfile
from pathlib import Path
from xml.etree import ElementTree as ET


OO = "http://schemas.openxmlformats.org/"
W = "{" + OO + "wordprocessingml/2006/main}"
TYPES = "{" + OO + "package/2006/content-types}"
RELS = "{" + OO + "package/2006/relationships}"
SPACE = "{http://www.w3.org/XML/1998/namespace}space"
MAIN = "word/document.xml"
PARTS = {"[Content_Types].xml", "_rels/.rels", MAIN}
LIMIT = 4 * 1024 * 1024


def require(condition):
    if not condition:
        raise ValueError()


class TextMismatch(ValueError):
    """A structurally valid document contains different body text."""


def expected_fields(pairs):
    # A duplicate key must not silently substitute a different draft.
    require(len(pairs) == 2 and {k for k, _ in pairs} == {"title", "text"})
    require(all(isinstance(value, str) for _, value in pairs))
    return dict(pairs)


def read_parts(path):
    metadata = path.lstat()
    require(stat.S_ISREG(metadata.st_mode) and 22 <= metadata.st_size <= LIMIT)
    with path.open("rb") as stream:
        raw = stream.read(LIMIT + 1)
    require(len(raw) == metadata.st_size and raw.startswith(b"PK\x03\x04"))
    # A fresh package has no prefix, trailing bytes, ZIP comment or extra parts.
    require(raw[-22:-18] == b"PK\x05\x06" and raw[-2:] == b"\0\0")
    result = {}
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        entries = archive.infolist()
        require(len(entries) == len(PARTS) and set(archive.namelist()) == PARTS)
        require(sum(item.file_size for item in entries) <= LIMIT)
        for item in entries:
            require(item.orig_filename == item.filename and not item.comment)
            require(not item.flag_bits & 1 and not stat.S_ISLNK(item.external_attr >> 16))
            require(item.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED))
            data = archive.read(item)  # Read every member to EOF, including its CRC check.
            require(len(data) == item.file_size and b"\0" not in data and b"<!" not in data)
            result[item.filename] = ET.fromstring(data.decode("utf-8"))
    return result


def check(element, tag, attrs=None, children=(), text=None):
    """Reject extra content, including extra runs, fields and hidden paragraphs."""
    require(element.tag == tag and element.attrib == (attrs or {}))
    require([child.tag for child in element] == list(children))
    require(element.text == text and element.tail is None)
    return element


def check_package(parts):
    types = check(parts["[Content_Types].xml"], TYPES + "Types",
                  children=[TYPES + "Default", TYPES + "Default", TYPES + "Override"])
    check(types[0], TYPES + "Default", {
        "Extension": "rels", "ContentType": "application/vnd.openxmlformats-package.relationships+xml",
    })
    check(types[1], TYPES + "Default", {"Extension": "xml", "ContentType": "application/xml"})
    check(types[2], TYPES + "Override", {
        "PartName": "/" + MAIN,
        "ContentType": "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
    })
    root = check(parts["_rels/.rels"], RELS + "Relationships", children=[RELS + "Relationship"])
    check(root[0], RELS + "Relationship", {
        "Id": "rId1", "Type": OO + "officeDocument/2006/relationships/officeDocument", "Target": MAIN,
    })


def paragraph(node, title=False):
    props, run = check(node, W + "p", children=[W + "pPr", W + "r"])
    style, text = check(run, W + "r", children=[W + "rPr", W + "t"])
    if title:
        check(props, W + "pPr", children=[W + "keepNext", W + "spacing"])
        check(props[0], W + "keepNext")
        check(props[1], W + "spacing", {W + "after": "220"})
        check(style, W + "rPr", children=[W + "b", W + "color", W + "sz"])
        check(style[0], W + "b")
        check(style[1], W + "color", {W + "val": "153C39"})
        check(style[2], W + "sz", {W + "val": "42"})
    else:
        check(props, W + "pPr", children=[W + "spacing"])
        check(props[0], W + "spacing", {W + "after": "160", W + "line": "320", W + "lineRule": "auto"})
        check(style, W + "rPr", children=[W + "sz"])
        check(style[0], W + "sz", {W + "val": "24"})
    require(text.text and text.text.strip())
    check(text, W + "t", {} if title else {SPACE: "preserve"}, text=text.text)
    return text.text


def verify(path, title, text):
    require(title.strip())
    parts = read_parts(path)
    check_package(parts)
    document = check(parts[MAIN], W + "document", children=[W + "body"])
    # The Rust writer splits only on LF or CRLF, drops blank lines and
    # preserves indentation, tabs and trailing spaces on nonempty lines.
    lines = [line.rstrip("\r") for line in text.split("\n") if line.strip()]
    body = check(document[0], W + "body", children=[W + "p"] * (1 + max(1, len(lines))) + [W + "sectPr"])
    require(paragraph(body[0], title=True) == title)
    if not lines:
        check(body[1], W + "p")
    actual = [paragraph(body[index]) for index in range(1, len(lines) + 1)]
    section = check(body[-1], W + "sectPr", children=[W + "pgSz", W + "pgMar"])
    check(section[0], W + "pgSz", {W + "w": "11906", W + "h": "16838"})
    check(section[1], W + "pgMar", {W + edge: "1440" for edge in ("top", "right", "bottom", "left")})
    if actual != lines:
        raise TextMismatch()


if __name__ == "__main__":
    try:
        require(len(sys.argv) == 2)
        payload = sys.stdin.buffer.read(262145)
        require(len(payload) <= 262144)
        expected = json.loads(payload.decode("utf-8"), object_pairs_hook=expected_fields)
        verify(Path(sys.argv[1]), **expected)
    except TextMismatch:
        print("text-mismatch")
        sys.exit(2)
    except Exception:
        sys.exit(1)
    print("verified")
