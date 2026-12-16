"""Offline scorer for the fixed North Pier task. Never used for request routing."""

import sys
from xml.etree import ElementTree as ET
from zipfile import ZipFile


def require(ok, message):
    if not ok:
        raise ValueError(message)


def check_facts(summary):
    # Separate the fixture's close date from its generation date and the comparison day.
    normalized = " ".join(summary.casefold().replace(",", "").split())
    words = {word.strip(".:;()[]*+—") for word in normalized.split()}
    require("december 15 2026" in normalized, "Missing close date")
    for fact in ("300", "$31500", "$1500", "$30000", "20%", "online", "$18000"):
        require(fact in words, f"Missing fixture fact: {fact}")
    require("december 16 2026" not in normalized, "Wrong report date")
    require("-20%" not in normalized, "Wrong comparison sign")


def verify(path, reviewed):
    with ZipFile(path) as archive:
        require(sorted(archive.namelist()) == [
            "[Content_Types].xml", "_rels/.rels", "word/document.xml"
        ], "Unexpected package parts")
        require(archive.testzip() is None, "Invalid ZIP")
        document = ET.fromstring(archive.read("word/document.xml"))
    ns = "{http://schemas.openxmlformats.org/wordprocessingml/2006/main}"
    paragraphs = ["".join(t.text or "" for t in p.iter(ns + "t"))
                  for p in document.findall(f"{ns}body/{ns}p")]
    require(paragraphs and paragraphs[0] == "North Pier daily sales", "Wrong title")
    lines = [line for line in reviewed.splitlines() if line.strip()]
    require(paragraphs[1:] == lines, "Document differs from reviewed text")
    summary = " ".join(lines)
    check_facts(summary)
    # Negative controls distinguish a wrong day and a missing or corrupt figure.
    normalized = " ".join(summary.replace(",", "").split())
    for bad in (
        normalized.replace("15 2026", "16 2026"),
        normalized.replace("$30000", "$29999"),
        normalized.replace("20%", "-20%"),
        " ".join("301" if word.strip(".:;()[]*+—") == "300" else word
                 for word in normalized.split()),
    ):
        require(bad != normalized, "Negative control did not alter the summary")
        try:
            check_facts(bad)
        except ValueError:
            continue
        raise ValueError("Corrupt report passed the fixture checks")
    print("Verified Word text, report day, fixture values and negative controls.")


if __name__ == "__main__":
    verify(sys.argv[1], sys.argv[2])
