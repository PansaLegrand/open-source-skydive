"""Verify a native clustered column chart and independently reopen its source sheet."""

from drawing import color, geometry, shape_name
from opc import A, C, MIME, P, RID, X, Package, children, leaf, literal, require


def fields(node, names, ns=C, attrs=None):
    return children(node, *(ns + name for name in names.split()), attrs=attrs)


def val(node, number):
    leaf(node, {"val": str(number)})


def sheet_styles(root):
    fonts, fills, borders, base, cells, styles = fields(
        root, "fonts fills borders cellStyleXfs cellXfs cellStyles", X,
    )
    font, = children(fonts, X + "font", attrs={"count": "1"})
    size, name = fields(font, "sz name", X)
    val(size, 11)
    val(name, "Arial")
    for fill, pattern in zip(fields(fills, "fill fill", X, {"count": "2"}), ("none", "gray125")):
        child, = children(fill, X + "patternFill")
        leaf(child, {"patternType": pattern})
    border, = children(borders, X + "border", attrs={"count": "1"})
    for side in fields(border, "left right top bottom diagonal", X):
        leaf(side)
    for group in (base, cells):
        style, = children(group, X + "xf", attrs={"count": "1"})
        attrs = {"numFmtId": "0", "fontId": "0", "fillId": "0", "borderId": "0"}
        if group is cells:
            attrs["xfId"] = "0"
        leaf(style, attrs)
    normal, = children(styles, X + "cellStyle", attrs={"count": "1"})
    leaf(normal, {"name": "Normal", "xfId": "0", "builtinId": "0"})


def string_cell(cell, address, expected):
    # Formula-like labels must remain literal inline strings.
    inline, = children(cell, X + "is", attrs={"r": address, "t": "inlineStr"})
    text, = children(inline, X + "t")
    literal(text, expected)


def workbook(raw, labels, values, series):
    pkg = Package(raw)
    main = pkg.link("", "officeDocument")
    require(main == "xl/workbook.xml")
    root = pkg.read(main, "spreadsheetml.sheet.main+xml", X + "workbook")
    sheets, = children(root, X + "sheets")
    sheet, = children(sheets, X + "sheet")
    leaf(sheet, {"name": "Data", "sheetId": "1", RID: "rId1"})
    target = pkg.link(main, "worksheet", sheet.attrib[RID])
    styles = pkg.link(main, "styles")
    require(target == "xl/worksheets/sheet1.xml" and styles == "xl/styles.xml")
    sheet_styles(pkg.read(styles, "spreadsheetml.styles+xml", X + "styleSheet"))
    root = pkg.read(target, "spreadsheetml.worksheet+xml", X + "worksheet")
    columns, data = fields(root, "cols sheetData", X)
    for i, col in enumerate(fields(columns, "col col", X), 1):
        leaf(col, {"min": str(i), "max": str(i), "width": "40" if i == 1 else "42", "customWidth": "1"})

    header, *rows, note = children(data, *([X + "row"] * (len(labels) + 2)))
    a, b = fields(header, "c c", X, {"r": "1"})
    string_cell(a, "A1", "Category")
    string_cell(b, "B1", series)
    for n, row in enumerate(rows, 2):
        category, amount = fields(row, "c c", X, {"r": str(n)})
        string_cell(category, "A" + str(n), labels[n - 2])
        cell_value, = children(amount, X + "v", attrs={"r": "B" + str(n)})
        literal(cell_value, str(values[n - 2]))
    last = str(len(labels) + 3)
    source, = children(note, X + "c", attrs={"r": last})
    string_cell(source, "A" + last, "Source: Synthetic presentation brief")
    pkg.finish()


def chart_text(root, points):
    body, style, para = fields(root, "bodyPr lstStyle p", A)
    leaf(body)
    leaf(style)
    props, end = fields(para, "pPr endParaRPr", A)
    leaf(end)
    run, = children(props, A + "defRPr")
    ink, face = fields(run, "solidFill latin", A, {"sz": str(100 * points)})
    color(ink, "123D38")
    leaf(face, {"typeface": "Arial"})


def appearance(node, rgb=None):
    fill, stroke = fields(node, "solidFill ln" if rgb else "noFill ln", A)
    if rgb:
        color(fill, rgb)
    else:
        leaf(fill)
    empty, = children(stroke, A + "noFill")
    leaf(empty)


def series_reference(axis, column, expected):
    kind = "str" if column == "A" else "num"
    reference, = children(axis, C + kind + "Ref")
    formula, cache = children(reference, C + "f", C + kind + "Cache")
    literal(formula, f"Data!${column}$2:${column}${len(expected) + 1}")
    tags = [C + "ptCount"] + [C + "pt"] * len(expected)
    if kind == "num":
        tags.insert(0, C + "formatCode")
    entries = children(cache, *tags)
    if kind == "num":
        literal(entries[0], "0")
        entries = entries[1:]
    val(entries[0], len(expected))
    for i, point in enumerate(entries[1:]):
        value, = children(point, C + "v", attrs={"idx": str(i)})
        literal(value, str(expected[i]))


def axes(categories, values, nonnegative):
    cat_id, scale, deleted, position, major, minor, label, border, text, cross, at, align, offset = fields(
        categories, "axId scaling delete axPos majorTickMark minorTickMark tickLblPos spPr txPr crossAx crosses lblAlgn lblOffset",
    )
    orientation, = children(scale, C + "orientation")
    val(orientation, "minMax")
    for node, value in ((cat_id, 1), (deleted, 0), (position, "b"), (major, "none"), (minor, "none"),
                        (label, "low"), (cross, 2), (at, "autoZero"), (align, "ctr"), (offset, 100)):
        val(node, value)
    line, = children(border, A + "ln")
    ink, = children(line, A + "solidFill")
    color(ink, "809B92")
    chart_text(text, 13)

    num_id, scale, deleted, position, label, cross, at, between = fields(
        values, "axId scaling delete axPos tickLblPos crossAx crosses crossBetween",
    )
    if nonnegative:
        orientation, base = fields(scale, "orientation min")
        val(base, 0)
    else:
        orientation, = children(scale, C + "orientation")
    val(orientation, "minMax")
    for node, value in ((num_id, 2), (deleted, 1), (position, "l"), (label, "none"),
                        (cross, 1), (at, "autoZero"), (between, "between")):
        val(node, value)


def chart_space(root, obj, palette, measure):
    labels, values = obj["labels"], obj["values"]
    language, chart, surface, text, book = fields(root, "lang chart spPr txPr externalData")
    val(language, "en-US")
    appearance(surface)
    chart_text(text, 13)
    hide, plot, visible = fields(chart, "autoTitleDeleted plotArea plotVisOnly")
    val(hide, 1)
    val(visible, 1)
    layout, bars, category_axis, number_axis, surface = fields(plot, "layout barChart catAx valAx spPr")
    leaf(layout)
    appearance(surface)
    axes(category_axis, number_axis, all(v >= 0 for v in values))
    direction, grouping, vary, series, data_labels, gap, x, y = fields(
        bars, "barDir grouping varyColors ser dLbls gapWidth axId axId",
    )
    for node, value in ((direction, "col"), (grouping, "clustered"), (vary, 0), (gap, 55), (x, 1), (y, 2)):
        val(node, value)
    index, order, title, style, *points, cats, nums = fields(
        series, "idx order tx spPr " + "dPt " * len(labels) + "cat val",
    )
    val(index, 0)
    val(order, 0)
    name, = children(title, C + "v")
    literal(name, measure)
    appearance(style, palette["accent"])
    for i, point in enumerate(points):
        idx, style = fields(point, "idx spPr")
        val(idx, i)
        appearance(style, palette["accent"] if i == len(labels) - 1 else palette["muted"])
    series_reference(cats, "A", labels)
    series_reference(nums, "B", values)
    fmt, style, place, *flags = fields(
        data_labels, "numFmt txPr dLblPos showLegendKey showVal showCatName showSerName showPercent showBubbleSize",
    )
    leaf(fmt, {"formatCode": "#,##0", "sourceLinked": "0"})
    chart_text(style, 16)
    val(place, "outEnd")
    for flag, value in zip(flags, (0, 1, 0, 0, 0, 0)):
        val(flag, value)
    update, = children(book, C + "autoUpdate", attrs={RID: "rId1"})
    val(update, 0)
    return book.attrib[RID]


def chart_frame(pkg, slide, frame, index, obj, palette, measure):
    metadata, transform, graphic = children(
        frame, P + "nvGraphicFramePr", P + "xfrm", A + "graphic",
    )
    ident, flags, props = fields(metadata, "cNvPr cNvGraphicFramePr nvPr", P)
    shape_name(ident, index, obj)
    leaf(flags)
    leaf(props)
    geometry(transform, obj)
    data, = children(graphic, A + "graphicData")
    chart, = children(data, C + "chart", attrs={"uri": C[1:-1]})
    rid = chart.attrib[RID]
    leaf(chart, {RID: rid})
    name = pkg.link(slide, "chart", rid)
    require(name.startswith("ppt/charts/chart") and name.endswith(".xml"))
    book_id = chart_space(pkg.read(name, "drawingml.chart+xml", C + "chartSpace"), obj, palette, measure)
    book = pkg.link(name, "package", book_id)
    require(book.startswith("ppt/embeddings/data") and book.endswith(".xlsx"))
    workbook(pkg.part(book, MIME + "spreadsheetml.sheet"), obj["labels"], obj["values"], measure)
