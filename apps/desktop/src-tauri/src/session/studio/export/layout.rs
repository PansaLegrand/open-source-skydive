//! A shared master and title placeholder keep the native object addressable.
use super::*;

pub(super) const GROUP: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;

pub(super) fn install(zip: &mut Package) -> Answer<()> {
    let title = r#"<p:sp><p:nvSpPr><p:cNvPr id="2" name="Title"/><p:cNvSpPr/><p:nvPr><p:ph type="title" idx="0"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x="723900" y="952500"/><a:ext cx="10744200" cy="952500"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr/><a:lstStyle/><a:p/></p:txBody></p:sp>"#;
    let namespaces = format!(r#"xmlns:p="{PML}" xmlns:a="{DML}" xmlns:r="{REL}""#);
    let tree = format!("<p:spTree>{GROUP}{title}</p:spTree>");
    zip.xml("ppt/slideMasters/slideMaster1.xml","presentationml.slideMaster+xml",&format!(r#"<p:sldMaster {namespaces}><p:cSld>{tree}</p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle/><p:bodyStyle/><p:otherStyle/></p:txStyles></p:sldMaster>"#))?;
    zip.rels(
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        &[
            ("slideLayout", "../slideLayouts/slideLayout1.xml".into()),
            ("theme", "../theme/theme1.xml".into()),
        ],
    )?;
    zip.xml("ppt/slideLayouts/slideLayout1.xml","presentationml.slideLayout+xml",&format!(r#"<p:sldLayout {namespaces} type="titleOnly" preserve="1"><p:cSld name="Editorial">{tree}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#))?;
    zip.rels(
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        &[("slideMaster", "../slideMasters/slideMaster1.xml".into())],
    )?;
    let mut colors = String::new();
    for (name, rgb) in [
        ("dk1", "0B3534"),
        ("lt1", "FFFFFF"),
        ("dk2", "244742"),
        ("lt2", "F9F8F2"),
        ("accent1", "087A62"),
        ("accent2", "4D7E90"),
        ("accent3", "E8965D"),
        ("accent4", "94BFB4"),
        ("accent5", "814D57"),
        ("accent6", "857B5C"),
        ("hlink", "087A62"),
        ("folHlink", "814D57"),
    ] {
        colors += &format!(r#"<a:{name}><a:srgbClr val="{rgb}"/></a:{name}>"#);
    }
    let font = format!(r#"<a:latin typeface="{FONT}"/><a:ea typeface=""/><a:cs typeface=""/>"#);
    let fill = r#"<a:solidFill><a:schemeClr val="phClr"/></a:solidFill>"#;
    let fills = fill.repeat(3);
    let lines = format!(r#"<a:ln w="12700">{fill}<a:prstDash val="solid"/></a:ln>"#).repeat(3);
    let effects = "<a:effectStyle><a:effectLst/></a:effectStyle>".repeat(3);
    zip.xml("ppt/theme/theme1.xml","theme+xml",&format!(r#"<a:theme xmlns:a="{DML}" name="Harbor"><a:themeElements><a:clrScheme name="Harbor">{colors}</a:clrScheme><a:fontScheme name="Editorial"><a:majorFont>{font}</a:majorFont><a:minorFont>{font}</a:minorFont></a:fontScheme><a:fmtScheme name="Flat"><a:fillStyleLst>{fills}</a:fillStyleLst><a:lnStyleLst>{lines}</a:lnStyleLst><a:effectStyleLst>{effects}</a:effectStyleLst><a:bgFillStyleLst>{fills}</a:bgFillStyleLst></a:fmtScheme></a:themeElements></a:theme>"#))
}
