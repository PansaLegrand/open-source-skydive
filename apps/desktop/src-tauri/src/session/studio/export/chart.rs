//! Keep the backing sheet, category cache and plotted series in sync.
//! Inline strings remain strings even when a label starts with '='.
use super::*;

const SHEET: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";

fn workbook(labels: &[String], values: &[i64], series: &str) -> Answer<Vec<u8>> {
    let mut book = Package::new();
    book.rels(
        "_rels/.rels",
        &[("officeDocument", "xl/workbook.xml".into())],
    )?;
    book.xml("xl/workbook.xml","spreadsheetml.sheet.main+xml",&format!(r#"<workbook xmlns="{SHEET}" xmlns:r="{REL}"><sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets></workbook>"#))?;
    book.rels(
        "xl/_rels/workbook.xml.rels",
        &[
            ("worksheet", "worksheets/sheet1.xml".into()),
            ("styles", "styles.xml".into()),
        ],
    )?;
    book.xml("xl/styles.xml","spreadsheetml.styles+xml",&format!(r#"<styleSheet xmlns="{SHEET}"><fonts count="1"><font><sz val="11"/><name val="{FONT}"/></font></fonts><fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills><borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs><cellXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/></cellXfs><cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles></styleSheet>"#))?;
    let mut rows = format!(
        r#"<row r="1"><c r="A1" t="inlineStr"><is><t>Category</t></is></c><c r="B1" t="inlineStr"><is><t>{series}</t></is></c></row>"#,
    );
    for (i, (label, value)) in labels.iter().zip(values).enumerate() {
        let n = i + 2;
        let text = escape(label.as_str());
        rows += &format!(
            r#"<row r="{n}"><c r="A{n}" t="inlineStr"><is><t>{text}</t></is></c><c r="B{n}"><v>{value}</v></c></row>"#
        );
    }
    let note = labels.len() + 3;
    rows += &format!(
        r#"<row r="{note}"><c r="A{note}" t="inlineStr"><is><t>Source: Synthetic presentation brief</t></is></c></row>"#
    );
    book.xml("xl/worksheets/sheet1.xml","spreadsheetml.worksheet+xml",&format!(r#"<worksheet xmlns="{SHEET}"><cols><col min="1" max="1" width="40" customWidth="1"/><col min="2" max="2" width="42" customWidth="1"/></cols><sheetData>{rows}</sheetData></worksheet>"#))?;
    book.finish()
}

pub(super) fn install(
    zip: &mut Package,
    item: &Item,
    id: usize,
    n: usize,
    r: usize,
    ink: &Colors,
    measure: &str,
) -> Answer<String> {
    let series = escape(measure);
    let labels = item.labels.as_ref().ok_or(BAD)?;
    let values = item.values.as_ref().ok_or(BAD)?;
    let count = labels.len();
    if count == 0 || count != values.len() {
        return Err(BAD);
    }
    let last = count + 1;
    let mut cat = String::new();
    let mut data = String::new();
    let mut colors = String::new();
    let accent = &ink.accent;
    for (idx, (label, v)) in labels.iter().zip(values).enumerate() {
        cat += &format!(
            r#"<c:pt idx="{idx}"><c:v>{}</c:v></c:pt>"#,
            escape(label.as_str())
        );
        data += &format!(r#"<c:pt idx="{idx}"><c:v>{v}</c:v></c:pt>"#);
        let color = if idx + 1 == count { accent } else { &ink.muted };
        colors += &format!(
            r#"<c:dPt><c:idx val="{idx}"/><c:spPr><a:solidFill><a:srgbClr val="{color}"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr></c:dPt>"#
        );
    }
    let text = |size| {
        format!(
            r#"<c:txPr><a:bodyPr/><a:lstStyle/><a:p><a:pPr><a:defRPr sz="{size}"><a:solidFill><a:srgbClr val="123D38"/></a:solidFill><a:latin typeface="{FONT}"/></a:defRPr></a:pPr><a:endParaRPr/></a:p></c:txPr>"#
        )
    };
    let label_style = text(1600);
    let axis_style = text(1300);
    let baseline = if values.iter().all(|v| *v >= 0) {
        r#"<c:min val="0"/>"#
    } else {
        ""
    };
    let chart = format!(
        r##"<c:chartSpace xmlns:c="{CHART}" xmlns:a="{DML}" xmlns:r="{REL}">
<c:lang val="en-US"/><c:chart><c:autoTitleDeleted val="1"/><c:plotArea><c:layout/>
<c:barChart><c:barDir val="col"/><c:grouping val="clustered"/><c:varyColors val="0"/>
<c:ser><c:idx val="0"/><c:order val="0"/><c:tx><c:v>{series}</c:v></c:tx>
<c:spPr><a:solidFill><a:srgbClr val="{accent}"/></a:solidFill><a:ln><a:noFill/></a:ln></c:spPr>{colors}
<c:cat><c:strRef><c:f>Data!$A$2:$A${last}</c:f><c:strCache><c:ptCount val="{count}"/>{cat}</c:strCache></c:strRef></c:cat>
<c:val><c:numRef><c:f>Data!$B$2:$B${last}</c:f><c:numCache><c:formatCode>0</c:formatCode><c:ptCount val="{count}"/>{data}</c:numCache></c:numRef></c:val></c:ser>
<c:dLbls><c:numFmt formatCode="#,##0" sourceLinked="0"/>{label_style}<c:dLblPos val="outEnd"/><c:showLegendKey val="0"/><c:showVal val="1"/><c:showCatName val="0"/><c:showSerName val="0"/><c:showPercent val="0"/><c:showBubbleSize val="0"/></c:dLbls>
<c:gapWidth val="55"/><c:axId val="1"/><c:axId val="2"/></c:barChart>
<c:catAx><c:axId val="1"/><c:scaling><c:orientation val="minMax"/></c:scaling><c:delete val="0"/><c:axPos val="b"/><c:majorTickMark val="none"/><c:minorTickMark val="none"/><c:tickLblPos val="low"/><c:spPr><a:ln><a:solidFill><a:srgbClr val="809B92"/></a:solidFill></a:ln></c:spPr>{axis_style}<c:crossAx val="2"/><c:crosses val="autoZero"/><c:lblAlgn val="ctr"/><c:lblOffset val="100"/></c:catAx>
<c:valAx><c:axId val="2"/><c:scaling><c:orientation val="minMax"/>{baseline}</c:scaling><c:delete val="1"/><c:axPos val="l"/><c:tickLblPos val="none"/><c:crossAx val="1"/><c:crosses val="autoZero"/><c:crossBetween val="between"/></c:valAx>
<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr></c:plotArea><c:plotVisOnly val="1"/></c:chart>
<c:spPr><a:noFill/><a:ln><a:noFill/></a:ln></c:spPr>{axis_style}
<c:externalData r:id="rId1"><c:autoUpdate val="0"/></c:externalData></c:chartSpace>"##
    );
    zip.xml(
        &format!("ppt/charts/chart{n}.xml"),
        "drawingml.chart+xml",
        &chart,
    )?;
    zip.add(
        &format!("ppt/embeddings/data{n}.xlsx"),
        "spreadsheetml.sheet",
        &workbook(labels, values, &series)?,
    )?;
    zip.rels(
        &format!("ppt/charts/_rels/chart{n}.xml.rels"),
        &[("package", format!("../embeddings/data{n}.xlsx"))],
    )?;
    let name = item.name(id);
    let bounds = item.geometry("p:xfrm")?;
    Ok(format!(
        r#"<p:graphicFrame><p:nvGraphicFramePr>{name}<p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr>{bounds}<a:graphic><a:graphicData uri="{CHART}"><c:chart xmlns:c="{CHART}" r:id="rId{r}"/></a:graphicData></a:graphic></p:graphicFrame>"#
    ))
}
