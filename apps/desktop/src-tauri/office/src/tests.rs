use super::*;
use zip::write::SimpleFileOptions;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const P: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const MAIN: &str = "word/document.xml";
const SLIDE: &str = "ppt/slides/slide1.xml";

fn zip_parts(parts: &Parts) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, part) in parts {
        zip.start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .unwrap();
        zip.write_all(part).unwrap();
    }
    zip.finish().unwrap().into_inner()
}
fn package(main: &str, kind: &str, other: &str) -> Parts {
    let ct = format!(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Override PartName="/{main}" ContentType="application/vnd.openxmlformats-officedocument.{kind}+xml"/>{other}</Types>"#
    );
    let root = links("officeDocument", main);
    Parts::from([
        ("[Content_Types].xml".into(), ct.into_bytes()),
        ("_rels/.rels".into(), root),
    ])
}
fn links(kind: &str, path: &str) -> Vec<u8> {
    format!(r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rel1" Type="{R}/{kind}" Target="{path}"/></Relationships>"#).into_bytes()
}
fn word_doc(body: &str) -> Parts {
    let mut parts = package(MAIN, "wordprocessingml.document.main", "");
    parts.insert(
        MAIN.into(),
        format!(r#"<z:document xmlns:z="{W}"><z:body>{body}</z:body></z:document>"#).into_bytes(),
    );
    parts
}
const MATCH: &str = "<z:p><z:r><z:t>Draft</z:t></z:r></z:p>";

#[test]
fn word_escapes_split_unicode_and_preserves_runs_headers_and_media() {
    let mut parts = word_doc(
        r#"<z:p><z:r><z:rPr><z:b/></z:rPr><z:t>山 &amp; D</z:t></z:r><z:r><z:rPr><z:i/></z:rPr><z:t>raft! Draft</z:t></z:r></z:p>"#,
    );
    parts.insert("word/header1.xml".into(), b"Draft".to_vec());
    parts.insert("word/media/image1.png".into(), vec![255, 0, 2, 76]);
    let edited = replace(&zip_parts(&parts), "docx", "Draft", "章<&").unwrap();
    assert_eq!((edited.count, edited.affected), (2, 1));
    let copy = unpack(&edited.bytes).unwrap();
    let xml = std::str::from_utf8(&copy[MAIN]).unwrap();
    assert!(xml.contains("<z:b/></z:rPr><z:t>山 &amp; 章</z:t>"));
    assert!(xml.contains("<z:i/></z:rPr><z:t>&lt;&amp;! 章&lt;&amp;</z:t>"));
    for (name, part) in parts {
        if name != MAIN {
            assert_eq!(copy[&name], part);
        }
    }
}

#[test]
fn word_whitespace_deletion_multiple_matches_and_line_boundaries() {
    let data=zip_parts(&word_doc("<z:p><z:r><z:t>Dr</z:t><z:tab/><z:t>aft</z:t></z:r></z:p><z:p><z:r><z:t>DraftDraft</z:t></z:r></z:p>"));
    let edit = replace(&data, "docx", "Draft", " Final ").unwrap();
    assert_eq!(edit.count, 2);
    let parts = unpack(&edit.bytes).unwrap();
    assert!(std::str::from_utf8(&parts[MAIN])
        .unwrap()
        .contains(r#"<z:t xml:space="preserve"> Final  Final </z:t>"#));
    assert_eq!(replace(&data, "docx", "Draft", "").unwrap().count, 2);
    let barrier = zip_parts(&word_doc(
        "<z:p><z:r><z:t>Dr</z:t></z:r></z:p><z:p><z:r><z:t>aft</z:t></z:r></z:p>",
    ));
    assert!(replace(&barrier, "docx", "Draft", "Final").is_err());
    for (from, to) in [
        ("draft", "x"),
        ("Draft", "Draft"),
        ("", "x"),
        ("Draft", "\u{0000}"),
    ] {
        assert!(replace(&data, "docx", from, to).is_err());
    }
}

#[test]
fn presentation_updates_only_linked_slides_including_split_styled_runs() {
    let mut parts = package(
        "ppt/presentation.xml",
        "presentationml.presentation.main",
        &format!(
            r#"<Override PartName="/{SLIDE}" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#
        ),
    );
    parts.insert("ppt/presentation.xml".into(),format!(r#"<p:presentation xmlns:p="{P}" xmlns:m="{R}"><p:sldIdLst><p:sldId m:id="rel1"/></p:sldIdLst></p:presentation>"#).into_bytes());
    parts.insert(
        "ppt/_rels/presentation.xml.rels".into(),
        links("slide", "slides/slide1.xml"),
    );
    let slide = format!(
        r#"<p:sld xmlns:p="{P}" xmlns:a="{A}"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:rPr b="1"/><a:t>Dr</a:t></a:r><a:r><a:rPr i="1"/><a:t>aft</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld><p:extLst><a:p><a:r><a:t>Draft</a:t></a:r></a:p></p:extLst></p:sld>"#
    );
    for path in [
        SLIDE,
        "ppt/notesSlides/notesSlide1.xml",
        "ppt/slides/slide9.xml",
    ] {
        parts.insert(path.into(), slide.as_bytes().to_vec());
    }
    let edit = replace(&zip_parts(&parts), "pptx", "Draft", "Release").unwrap();
    assert_eq!((edit.count, edit.affected), (1, 1));
    let output = unpack(&edit.bytes).unwrap();
    let expected = slide.replace(">Dr<", ">Re<").replace(">aft<", ">lease<");
    assert_eq!(output[SLIDE], expected.as_bytes());
    for (name, part) in &parts {
        if name != SLIDE {
            assert_eq!(&output[name], part);
        }
    }
    parts.insert(
        "ppt/_rels/presentation.xml.rels".into(),
        links("slide", "../notesSlides/notesSlide1.xml"),
    );
    assert!(replace(&zip_parts(&parts), "pptx", "Draft", "Final").is_err());
}

#[test]
fn unsafe_packages_and_malformed_xml_fail_closed() {
    let parts = word_doc(MATCH);
    let source = zip_parts(&parts);
    let reject = |buf: &[u8]| assert!(replace(buf, "docx", "Draft", "Final").is_err());
    reject(&source[..source.len() - 7]);
    assert!(replace(&source, "pptx", "Draft", "Final").is_err());
    for path in [
        "word/vbaProject.bin",
        "_xmlsignatures/sig1.xml",
        "../../outside",
        "/absolute.txt",
        "word/../entry",
        "C:/tmp",
        "word/%2e%2e/file",
        "word/DOCUMENT.xml",
    ] {
        let mut bad = parts.clone();
        bad.insert(path.into(), vec![1, 2, 3]);
        reject(&zip_parts(&bad));
    }
    for xml in [
        "<z:t>Draft",
        "<z:p>\u{0000}</z:p>",
        "<!DOCTYPE unexpected>",
        "<z:fldSimple/>",
        "<z:r>&bogus;</z:r>",
    ] {
        reject(&zip_parts(&word_doc(&format!("{MATCH}{xml}"))));
    }
    let mut encrypted = source.clone();
    encrypted[6] |= 1;
    reject(&encrypted);
    let mut dup = parts.clone();
    dup.insert("foo1".into(), vec![1]);
    dup.insert("foo2".into(), vec![2]);
    let mut bytes = zip_parts(&dup);
    while let Some(n) = bytes.windows(4).position(|s| s == b"foo2") {
        bytes[n + 3] = b'1';
    }
    reject(&bytes);
}

#[test]
fn reject_expansion_before_allocating_a_result() {
    let mut parts = word_doc(MATCH);
    parts.insert("word/oversize.xml".into(), vec![0; XML + 1]);
    assert!(matches!(
        replace(&zip_parts(&parts), "docx", "Draft", "Final"),
        Err(LIMIT)
    ));
    let data = zip_parts(&word_doc(&format!(
        "<z:p><z:r><z:t>{}</z:t></z:r></z:p>",
        "m".repeat(MATCHES + 1)
    )));
    assert!(matches!(replace(&data, "docx", "m", "n"), Err(LIMIT)));
}

#[test]
fn new_word_documents_have_only_the_expected_parts_and_literal_text() {
    for title in [None, Some("Notes & plans")] {
        let body = if title.is_some() { "Budget < 400" } else { "" };
        let bytes = docx(title, body).unwrap();
        let parts = unpack(&bytes).unwrap();
        assert_eq!(parts.len(), 3);
        assert!(parts.contains_key("[Content_Types].xml"));
        assert!(parts.contains_key("_rels/.rels"));
        let xml = std::str::from_utf8(&parts[MAIN]).unwrap();
        if title.is_some() {
            assert!(xml.contains("Notes &amp; plans"));
            assert!(xml.contains("Budget &lt; 400"));
        } else {
            assert!(xml.contains("<w:p/>"));
            assert!(!xml.contains("<w:t"));
        }
    }
    let multi = docx(Some("Brief"), "First section.\n\nSecond section.").unwrap();
    let multi_parts = unpack(&multi).unwrap();
    let multi_xml = std::str::from_utf8(&multi_parts[MAIN]).unwrap();
    assert!(multi_xml.contains("First section."));
    assert!(multi_xml.contains("Second section."));
    assert_eq!(multi_xml.matches("<w:p>").count(), 3);
}
