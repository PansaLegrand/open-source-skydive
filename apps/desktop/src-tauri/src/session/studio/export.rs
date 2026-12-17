//! Serialize a verified composition to an editable, self-contained Office
//! package. This isolated writer has no ability to open an existing file.
//! All part paths and relationships are generated here, never by a model.
use crate::agent::Answer;
use quick_xml::escape::escape;
use serde::Deserialize;
use serde_json::Value;
use std::io::{Cursor, Write};
use zip::{write::SimpleFileOptions, ZipWriter};
mod chart;
mod layout;
const BAD: &str = "Invalid presentation snapshot.";
const XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const DML: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PML: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const MIME: &str = "application/vnd.openxmlformats-officedocument";
const FONT: &str = "Arial";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Colors {
    paper: String,
    dark: String,
    light: String,
    body: String,
    subtitle: String,
    caption: String,
    bright: String,
    accent: String,
    muted: String,
}

fn colors(snapshot: &Value) -> Answer<Colors> {
    const THEMES: &str = include_str!("../../../../../../benchmarks/presentation/palettes.json");
    let mut options: std::collections::HashMap<String, Colors> =
        serde_json::from_str(THEMES).map_err(|_| BAD)?;
    options
        .remove(snapshot["palette"].as_str().ok_or(BAD)?)
        .ok_or(BAD)
}

struct Package {
    archive: ZipWriter<Cursor<Vec<u8>>>,
    types: String,
}

impl Package {
    fn new() -> Self {
        Self {
            archive: ZipWriter::new(Cursor::new(vec![])),
            types: String::from(
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#,
            ),
        }
    }
    fn add(&mut self, path: &str, kind: &str, data: &[u8]) -> Answer<()> {
        if !kind.is_empty() {
            self.types += &format!(r#"<Override PartName="/{path}" ContentType="{MIME}.{kind}"/>"#);
        }
        self.archive
            .start_file(path, SimpleFileOptions::default())
            .map_err(|_| BAD)?;
        self.archive.write_all(data).map_err(|_| BAD)
    }
    fn xml(&mut self, path: &str, kind: &str, xml: &str) -> Answer<()> {
        self.add(path, kind, format!("{XML}{xml}").as_bytes())
    }
    fn rels(&mut self, path: &str, links: &[(&str, String)]) -> Answer<()> {
        let mut data = String::from(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        );
        for (i, (kind, to)) in links.iter().enumerate() {
            let n = i + 1;
            data += &format!(r#"<Relationship Id="rId{n}" Type="{REL}/{kind}" Target="{to}"/>"#);
        }
        data += "</Relationships>";
        self.xml(path, "", &data)
    }
    fn finish(mut self) -> Answer<Vec<u8>> {
        let types = std::mem::take(&mut self.types) + "</Types>";
        self.xml("[Content_Types].xml", "", &types)?;
        Ok(self.archive.finish().map_err(|_| BAD)?.into_inner())
    }
}

#[derive(Deserialize)]
struct Sheet {
    id: u64,
    objects: Vec<Item>,
}
#[derive(Deserialize)]
struct Item {
    id: u64,
    kind: String,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    text: Option<String>,
    points: Option<u32>,
    labels: Option<Vec<String>>,
    values: Option<Vec<i64>>,
}
impl Item {
    fn geometry(&self, tag: &str) -> Answer<String> {
        if self.x < 0
            || self.y < 0
            || self.width <= 0
            || self.height <= 0
            || self.x > 1280 - self.width
            || self.y > 720 - self.height
        {
            return Err(BAD);
        }
        let [x, y, w, h] = [self.x, self.y, self.width, self.height].map(|n| n * 9525);
        Ok(format!(
            r#"<{tag}><a:off x="{x}" y="{y}"/><a:ext cx="{w}" cy="{h}"/></{tag}>"#
        ))
    }
    fn name(&self, id: usize) -> String {
        format!(r#"<p:cNvPr id="{id}" name="Object {}"/>"#, self.id)
    }
    fn shape(&self, id: usize, dark: bool, ink: &Colors) -> Answer<String> {
        let title = self.kind == "title";
        let text = self.text.as_deref().ok_or(BAD)?;
        let size = self.points.filter(|n| (8..=144).contains(n)).ok_or(BAD)? * 100;
        let rgb = match (&*self.kind, dark) {
            ("title", true) => &ink.light,
            ("title", false) => &ink.dark,
            ("body", true) => &ink.subtitle,
            ("body", false) => &ink.body,
            ("caption", true) => &ink.bright,
            ("caption", false) => &ink.caption,
            _ => return Err(BAD),
        };
        let bold = u8::from(title);
        let ph = if title {
            r#"<p:ph type="title" idx="0"/>"#
        } else {
            ""
        };
        let mut body = String::new();
        for line in text.split('\n') {
            let literal = escape(line);
            body += &format!(
                r#"<a:p><a:pPr algn="l" marL="0" indent="0"><a:buNone/></a:pPr><a:r><a:rPr lang="en-US" sz="{size}" b="{bold}"><a:solidFill><a:srgbClr val="{rgb}"/></a:solidFill><a:latin typeface="{FONT}"/></a:rPr><a:t>{literal}</a:t></a:r><a:endParaRPr lang="en-US" sz="{size}"/></a:p>"#
            );
        }
        let name = self.name(id);
        let bounds = self.geometry("a:xfrm")?;
        Ok(format!(
            r#"<p:sp><p:nvSpPr>{name}<p:cNvSpPr txBox="1"/><p:nvPr>{ph}</p:nvPr></p:nvSpPr><p:spPr>{bounds}<a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></p:spPr><p:txBody><a:bodyPr wrap="square" lIns="0" tIns="0" rIns="0" bIns="0" anchor="t"><a:noAutofit/></a:bodyPr><a:lstStyle/>{body}</p:txBody></p:sp>"#
        ))
    }
}

pub(super) fn encode(snapshot: &Value) -> Answer<Vec<u8>> {
    let sheets: Vec<Sheet> = serde_json::from_value(snapshot["pages"].clone()).map_err(|_| BAD)?;
    if sheets.is_empty() || sheets.len() > 32 {
        return Err(BAD);
    }
    let ink = colors(snapshot)?;
    let mut zip = Package::new();
    layout::install(&mut zip)?;
    let mut refs = vec![("slideMaster", "slideMasters/slideMaster1.xml".to_string())];
    let mut slides = String::new();
    let mut charts = 0;
    for (i, sheet) in sheets.iter().enumerate() {
        let n = i + 1;
        refs.push(("slide", format!("slides/slide{n}.xml")));
        slides += &format!(r#"<p:sldId id="{}" r:id="rId{}"/>"#, 256 + i, n + 1);
        let mut links = vec![("slideLayout", "../slideLayouts/slideLayout1.xml".to_owned())];
        let dark = i == 0 && !sheet.objects.iter().any(|a| a.kind == "chart");
        let bg = if dark { &ink.dark } else { &ink.paper };
        let mut shapes = String::new();
        for (k, item) in sheet.objects.iter().enumerate() {
            if item.kind == "chart" {
                charts += 1;
                links.push(("chart", format!("../charts/chart{charts}.xml")));
                let label = sheet
                    .objects
                    .iter()
                    .find(|a| a.kind == "caption")
                    .or_else(|| sheet.objects.iter().find(|a| a.kind == "title"))
                    .and_then(|a| a.text.as_deref())
                    .ok_or(BAD)?;
                shapes += &chart::install(&mut zip, item, k + 2, charts, links.len(), &ink, label)?;
            } else {
                shapes += &item.shape(k + 2, dark, &ink)?;
            }
        }
        let group = layout::GROUP;
        let xml = format!(
            r#"<p:sld xmlns:p="{PML}" xmlns:a="{DML}" xmlns:r="{REL}"><p:cSld name="Page {}"><p:bg><p:bgPr><a:solidFill><a:srgbClr val="{bg}"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{group}{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#,
            sheet.id
        );
        zip.xml(
            &format!("ppt/slides/slide{n}.xml"),
            "presentationml.slide+xml",
            &xml,
        )?;
        zip.rels(&format!("ppt/slides/_rels/slide{n}.xml.rels"), &links)?;
    }
    zip.rels(
        "_rels/.rels",
        &[("officeDocument", "ppt/presentation.xml".into())],
    )?;
    zip.rels("ppt/_rels/presentation.xml.rels", &refs)?;
    zip.xml("ppt/presentation.xml","presentationml.presentation.main+xml",&format!(r#"<p:presentation xmlns:p="{PML}" xmlns:a="{DML}" xmlns:r="{REL}"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>{slides}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000" type="screen16x9"/><p:notesSz cx="6858000" cy="9144000"/></p:presentation>"#))?;
    zip.finish()
}
