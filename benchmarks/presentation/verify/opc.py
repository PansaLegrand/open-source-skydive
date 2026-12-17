"""Strict reader for the synthetic OOXML packages. Never extract or follow a URI."""

import io
import posixpath
import re
import stat
import struct
import zipfile
import zlib
from xml.etree import ElementTree as ET

OFFICE = "http://schemas.openxmlformats.org/"
R = OFFICE + "officeDocument/2006/relationships"
RELS = "{" + OFFICE + "package/2006/relationships}"
TYPES = "{" + OFFICE + "package/2006/content-types}"
MIME = "application/vnd.openxmlformats-officedocument."
RID = "{" + R + "}id"
P = "{" + OFFICE + "presentationml/2006/main}"
A = "{" + OFFICE + "drawingml/2006/main}"
C = "{" + OFFICE + "drawingml/2006/chart}"
X = "{" + OFFICE + "spreadsheetml/2006/main}"
LIMIT = 16 * 1024 * 1024


class Invalid(ValueError):
    """Outside the supported test package profile, including malformed input."""


class Mismatch(ValueError):
    """The reopened content differs from the independent expected state."""


def require(condition):
    if not condition:
        raise Invalid()


def expect(condition):
    if not condition:
        raise Mismatch()


def load(path):
    meta = path.lstat()
    require(stat.S_ISREG(meta.st_mode) and 22 <= meta.st_size <= LIMIT)
    with path.open("rb") as stream:
        raw = stream.read(LIMIT + 1)
    require(len(raw) == meta.st_size)
    return raw


def xml(raw):
    # Reject active declarations and all non-declaration processing instructions.
    require(b"\0" not in raw and b"<!" not in raw)
    document = text = raw.decode("utf-8-sig")
    if document.startswith("<?xml "):
        declaration, mark, text = document.partition("?>")
        require(mark and not re.search(r"encoding\s*=\s*['\"](?!utf-8['\"])", declaration, re.I))
    require("<?" not in text)
    return ET.fromstring(document)


def children(node, *tags, attrs=None):
    require(set(node.attrib) == set(attrs or {}))
    expect(node.attrib == (attrs or {}))
    require([e.tag for e in node] == list(tags))
    require(not (node.text or "").strip() and all(not (e.tail or "").strip() for e in node))
    return tuple(node)


def leaf(node, attrs=None):
    children(node, attrs=attrs)


def literal(node, value):
    require(not len(node) and not node.attrib)
    expect((node.text or "") == value)


def unpack(raw):
    """Check directory and local records, including duplicate names and hidden trailing data."""
    require(22 <= len(raw) <= LIMIT)
    sig, disk, start, count, total, size, offset, comment = struct.unpack("<4s4H2IH", raw[-22:])
    require(sig == b"PK\x05\x06" and not (disk or start or comment))
    require(0 < count == total <= 512 and offset + size == len(raw) - 22)
    files = {}
    folded = set()
    with zipfile.ZipFile(io.BytesIO(raw)) as archive:
        entries = archive.infolist()
        require(len(entries) == count and sum(i.file_size for i in entries) <= LIMIT)
        end = 0
        for item in sorted(entries, key=lambda i: i.header_offset):
            name = item.filename
            require(item.orig_filename == name and len(name) <= 180 and name.lower() not in folded)
            folded.add(name.lower())
            require(re.fullmatch(r"[A-Za-z0-9_.\[\]/-]+", name))
            require(all(piece not in ("", ".", "..") for piece in name.rstrip("/").split("/")))
            require(not item.comment and not item.extra and not item.flag_bits & ~0x806)
            require(not item.is_dir() and stat.S_IFMT(item.external_attr >> 16) in (0, stat.S_IFREG))
            require(item.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED))
            require(item.header_offset == end and end + 30 <= offset)
            header = struct.unpack_from("<4s5H3I2H", raw, end)
            require(header[0] == b"PK\x03\x04" and header[2:4] == (item.flag_bits, item.compress_type))
            require(header[6:9] == (item.CRC, item.compress_size, item.file_size))
            require(header[10] == 0 and raw[end + 30:end + 30 + header[9]] == name.encode("ascii"))
            start = end + 30 + header[9]
            end = start + item.compress_size
            require(end <= offset)
            # Bound inflation independently of the size stored in the ZIP.
            # Require one complete stream, including no unconsumed trailer.
            data = raw[start:end]
            if item.compress_type == zipfile.ZIP_DEFLATED:
                decoder = zlib.decompressobj(-zlib.MAX_WBITS)
                data = decoder.decompress(data, item.file_size + 1)
                require(decoder.eof and not decoder.unused_data and not decoder.unconsumed_tail)
            else:
                require(item.compress_size == item.file_size)
            require(len(data) == item.file_size and zlib.crc32(data) == item.CRC)
            files[name] = data
        require(end == offset)
    return files


class Package:
    """Every part must be reached through a checked, single-use relationship."""

    def __init__(self, raw):
        self.parts = unpack(raw)
        self.used = set()
        self.links = {}
        self.types = {}
        self.defaults = {}
        node = xml(self.parts.pop("[Content_Types].xml"))
        require(node.tag == TYPES + "Types" and not node.attrib and not (node.text or "").strip())
        for item in node:
            require(not len(item) and not (item.text or "").strip() and not (item.tail or "").strip())
            mime = item.attrib["ContentType"]
            if item.tag == TYPES + "Default":
                ext = item.attrib["Extension"]
                require(set(item.attrib) == {"Extension", "ContentType"} and ext not in self.defaults)
                require(mime == {
                    "rels": "application/vnd.openxmlformats-package.relationships+xml",
                    "xml": "application/xml",
                    "xlsx": MIME + "spreadsheetml.sheet",
                }[ext])
                self.defaults[ext] = mime
            else:
                require(item.tag == TYPES + "Override" and set(item.attrib) == {"ContentType", "PartName"})
                path = item.attrib["PartName"]
                require(path.startswith("/") and path[1:] in self.parts and path[1:] not in self.types)
                self.types[path[1:]] = mime

    def part(self, name, mime):
        require(name in self.parts and name not in self.used)
        require(self.types.get(name, self.defaults.get(name.rsplit(".", 1)[-1])) == mime)
        self.used.add(name)
        return self.parts[name]

    def read(self, name, mime, tag):
        node = xml(self.part(name, MIME + mime))
        require(node.tag == tag)
        return node

    def _relations(self, owner):
        folder, filename = posixpath.split(owner)
        relations = posixpath.join(folder, "_rels", filename + ".rels")
        node = xml(self.part(relations, "application/vnd.openxmlformats-package.relationships+xml"))
        require(node.tag == RELS + "Relationships" and not node.attrib and not (node.text or "").strip())
        links = {}
        for entry in node:
            require(entry.tag == RELS + "Relationship" and not len(entry))
            require(not (entry.text or "").strip() and not (entry.tail or "").strip())
            attrs = entry.attrib
            require(set(attrs) <= {"Id", "Type", "Target", "TargetMode"})
            require(attrs.get("TargetMode", "Internal") == "Internal")
            rid, target, kind = attrs["Id"], attrs["Target"], attrs["Type"]
            require(rid not in links and re.fullmatch(r"[a-zA-Z_][a-zA-Z0-9_.-]*", rid))
            require(not target.startswith("/") and re.fullmatch(r"[a-zA-Z0-9_.\-/]+", target))
            path = posixpath.normpath(posixpath.join(folder, target))
            require(path in self.parts and posixpath.relpath(path, folder or ".") == target)
            links[rid] = (kind, path)
        return links

    def link(self, owner, role, rid=None):
        if owner not in self.links:
            self.links[owner] = self._relations(owner)
        links = self.links[owner]
        kind = R + "/" + role
        if rid is None:
            matches = [key for key, edge in links.items() if edge[0] == kind]
            require(len(matches) == 1)
            rid = matches[0]
        require(rid in links)
        actual, target = links.pop(rid)
        require(actual == kind)
        return target

    def finish(self):
        require(set(self.parts) == self.used and not any(self.links.values()))
