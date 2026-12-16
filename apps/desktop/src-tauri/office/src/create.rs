use super::Result;
use std::io::{Cursor, Write};
use zip::{write::SimpleFileOptions, ZipWriter};

const CREATE: &str = "Could not prepare a new document.";

/// Encode the literal fields of a parsed `Request::Create`. An absent title
/// identifies the explicit blank-document request.
pub fn docx(title: Option<&str>, body: &str) -> Result<Vec<u8>> {
    // Only these three standard OOXML parts, with no stylesheets, external
    // relationships, macros, local paths, author or account metadata.
    let manifest = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#,
    );
    if let Some(title) = title {
        xml.push_str(r#"<w:p><w:pPr><w:keepNext/><w:spacing w:after="220"/></w:pPr><w:r><w:rPr><w:b/><w:color w:val="153C39"/><w:sz w:val="42"/></w:rPr><w:t>"#);
        xml.push_str(&quick_xml::escape::escape(title));
        xml.push_str("</w:t></w:r></w:p>");
        let paragraphs: Vec<&str> = body
            .lines()
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.trim().is_empty())
            .collect();
        if paragraphs.is_empty() {
            xml.push_str("<w:p/>");
        } else {
            for para in paragraphs {
                xml.push_str(r#"<w:p><w:pPr><w:spacing w:after="160" w:line="320" w:lineRule="auto"/></w:pPr><w:r><w:rPr><w:sz w:val="24"/></w:rPr><w:t xml:space="preserve">"#);
                xml.push_str(&quick_xml::escape::escape(para));
                xml.push_str("</w:t></w:r></w:p>");
            }
        }
    } else {
        xml.push_str("<w:p/>");
    }
    xml.push_str(r#"<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr></w:body></w:document>"#);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in [
        ("[Content_Types].xml", manifest),
        ("_rels/.rels", rels),
        ("word/document.xml", &xml),
    ] {
        writer
            .start_file(name, SimpleFileOptions::default())
            .map_err(|_| CREATE)?;
        writer.write_all(data.as_bytes()).map_err(|_| CREATE)?;
    }
    Ok(writer.finish().map_err(|_| CREATE)?.into_inner())
}
