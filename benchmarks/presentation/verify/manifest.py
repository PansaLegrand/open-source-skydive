"""Read the *expected* state supplied by the test, never from the export."""

import json
import re
from pathlib import Path

from opc import require

PIXEL = 9525  # EMUs per logical pixel at 96 dpi
WIDTH, HEIGHT = 1280, 720


def fields(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs))
    return obj


def scaled(number, factor):
    require(type(number) is int and 0 <= number <= 100000)
    return str(number * factor)


def identity(item):
    require(type(item) is dict and type(item["id"]) is int and item["id"] > 0)
    return item["id"]


def is_text(value, limit):
    return (type(value) is str and 0 < len(value) <= limit and value.strip() and
            not re.search(r"[\x00-\x09\x0b-\x1f\x7f-\x9f\u200b-\u200f\u202a-\u202e\u2066-\u2069\ufeff\ufffe\uffff]", value))


def separate(a, b):
    return any(a[p] + a[length] <= b[p] or b[p] + b[length] <= a[p]
               for p, length in (("x", "width"), ("y", "height")))


def validate_object(item):
    common = {"id", "kind", "x", "y", "width", "height"}
    require(common <= set(item))
    for key in ["x", "y", "width", "height"]:
        scaled(item[key], PIXEL)
    require(item["width"] > 0 and item["height"] > 0)
    require(item["x"] + item["width"] <= WIDTH and item["y"] + item["height"] <= HEIGHT)
    if item["kind"] == "chart":
        require(set(item) == common | {"labels", "values"})
        labels, values = item["labels"], item["values"]
        require(type(labels) is list and type(values) is list and 1 <= len(labels) == len(values) <= 12)
        require(all(is_text(label, 48) and "\n" not in label for label in labels))
        require(len(set(label.strip().lower() for label in labels)) == len(labels))
        require(all(type(value) is int and abs(value) < 2**53 for value in values))
    else:
        require(item["kind"] in ("title", "body", "caption"))
        require(set(item) <= common | {"text", "points", "font", "color", "bold", "italic", "align"})
        require(is_text(item["text"], 2000))
        require(type(item["points"]) is int and 8 <= item["points"] <= 96)
        if "font" in item:
            require(type(item["font"]) is str and item["font"].strip())
        if "color" in item:
            require(re.fullmatch(r"#?[0-9a-fA-F]{6}", item["color"]))
        for flag in ("bold", "italic"):
            require(flag not in item or type(item[flag]) is bool)
        require("align" not in item or item["align"] in ("left", "right", "center"))


def manifest(stream):
    data = stream.read(1048577)
    require(len(data) <= 1048576)
    deck = json.loads(data.decode("utf-8"), object_pairs_hook=fields)
    required = {"revision", "goal", "selected", "paused", "pages"}
    require(type(deck) is dict and set(deck) - {"pending", "unresolved", "palette"} == required)
    require(type(deck["revision"]) is int and deck["revision"] >= 0)
    require(type(deck["goal"]) is str and deck["paused"] is False and deck.get("unresolved", False) is False)
    require(type(deck.get("pending", 0)) is int and deck.get("pending", 0) == 0)
    palettes = json.loads((Path(__file__).resolve().parents[1] / "palettes.json").read_text(encoding="utf-8"))
    colors = palettes[deck.get("palette", "harbor")]
    require(all(re.fullmatch("[0-9A-F]{6}", ink) for ink in colors.values()))
    pages = deck["pages"]
    require(type(pages) is list and 1 <= len(pages) <= 32)
    page_ids = {identity(page) for page in pages}
    require(len(page_ids) == len(pages))
    require(deck["selected"] is None or (type(deck["selected"]) is int and deck["selected"] in page_ids))
    for page in pages:
        require(set(page) == {"id", "objects"})
        page["ink"] = colors
        objects = page["objects"]
        require(type(objects) is list and 0 < len(objects) <= 200)
        require(len({identity(item) for item in objects}) == len(objects))
        for i, item in enumerate(objects):
            validate_object(item)
            require(all(separate(item, other) for other in objects[:i]))
    # Session selection, pauses and the user's goal do not live in PPTX.
    return pages
