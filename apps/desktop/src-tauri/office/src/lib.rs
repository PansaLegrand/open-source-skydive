//! Prepare Word or PowerPoint copies in memory.
//! The host owns file selection, user review, write authority and publication.
//! This library accepts text and bytes. It never opens a file or a network connection.
#![forbid(unsafe_code)]
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read, Write},
};
use zip::{CompressionMethod, ZipArchive, ZipWriter};

mod create;
mod request;
pub mod xlsx;
mod xml;
pub use create::docx;
pub use request::{safe_name as safe_file_name, Request};
pub use xlsx::{read_docx, read_xlsx, xlsx as create_xlsx, SheetData};

type Result<T> = std::result::Result<T, &'static str>;
const CREATE_ERR: &str = "Could not prepare the spreadsheet package.";
const INVALID: &str = "This is not a supported Word or PowerPoint package.";
const PROTECTED: &str = "Encrypted, signed or active-content documents are unsupported.";
const LIMIT: &str = "The document exceeds the safe local editing limits.";
const FAILED: &str = "The edited copy could not be verified.";
const FILE: usize = 16 * 1024 * 1024;
const TOTAL: usize = 64 * 1024 * 1024;
const XML: usize = 8 * 1024 * 1024;
const MATCHES: usize = 10_000;

/// Verified replacement output and the counts shown at review.
pub struct Edit {
    pub bytes: Vec<u8>,
    pub count: usize,
    pub affected: usize,
}

type Parts = BTreeMap<String, Vec<u8>>;

fn safe_name(name: &str) -> bool {
    let path = name.strip_suffix('/').unwrap_or(name);
    !path.is_empty()
        && path.len() <= 512
        && path.is_ascii()
        && !path.contains(['\\', ':', '%', '?', '#'])
        && !path.chars().any(char::is_control)
        && path
            .split('/')
            .all(|p| !p.is_empty() && !p.ends_with(['.', ' ']))
}

fn active(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "vba",
        "macroenabled",
        "digital-signature",
        "_xmlsignatures",
        "activex",
        "oleobject",
        "embeddings/",
        "encryptedpackage",
        "encryptioninfo",
        ".sigs",
        "customui/",
    ]
    .iter()
    .any(|m| lower.contains(m))
}

fn word(data: &[u8], offset: usize) -> Result<usize> {
    Ok(u16::from_le_bytes(
        data.get(offset..offset + 2)
            .ok_or(INVALID)?
            .try_into()
            .map_err(|_| INVALID)?,
    ) as usize)
}

fn unpack(data: &[u8]) -> Result<Parts> {
    if data.len() > FILE {
        return Err(LIMIT);
    }
    // ZIP's name table coalesces duplicate names. Compare with the original
    // on-disk entry count before trusting any resolved package parts.
    let end = data
        .windows(4)
        .rposition(|s| s == b"PK\x05\x06")
        .ok_or(INVALID)?;
    let count = word(data, end + 10)?;
    if count > 2048 {
        return Err(LIMIT);
    }
    if end + 22 + word(data, end + 20)? != data.len()
        || word(data, end + 4)? != 0
        || word(data, end + 6)? != 0
        || word(data, end + 8)? != count
        || (end >= 20 && data.get(end - 20..end - 16) == Some(b"PK\x06\x07"))
        || !data.starts_with(b"PK\x03\x04")
    {
        return Err(INVALID);
    }
    let mut archive = ZipArchive::new(Cursor::new(data)).map_err(|_| INVALID)?;
    if archive.offset() != 0 || archive.len() != count || archive.zip64_comment().is_some() {
        return Err(INVALID);
    }
    let mut parts = Parts::new();
    let mut seen = BTreeSet::new();
    let mut remaining = TOTAL;
    let mut ranges = Vec::new();
    let directory = archive.central_directory_start();
    for i in 0..count {
        let mut file = archive.by_index(i).map_err(|_| PROTECTED)?;
        let name = file.name().to_owned();
        let start = usize::try_from(file.header_start()).map_err(|_| INVALID)?;
        let finish = file
            .data_start()
            .checked_add(file.compressed_size())
            .ok_or(INVALID)?;
        if start >= data.len()
            || finish > directory
            || data.get(start..start + 4) != Some(b"PK\x03\x04")
            || !safe_name(&name)
            || file.is_symlink()
            || !seen.insert(name.trim_end_matches('/').to_ascii_lowercase())
            || name.as_bytes() != file.name_raw()
            || data.get(start + 30..start + 30 + word(data, start + 26)?) != Some(file.name_raw())
        {
            return Err(INVALID);
        }
        ranges.push((file.header_start(), finish));
        if file.encrypted()
            || word(data, start + 6)? & 0x41 != 0
            || active(&name)
            || !matches!(
                file.compression(),
                CompressionMethod::Stored | CompressionMethod::Deflated
            )
        {
            return Err(PROTECTED);
        }
        let lower = name.to_ascii_lowercase();
        let max = remaining.min(if lower.ends_with(".xml") || lower.ends_with(".rels") {
            XML
        } else {
            FILE
        });
        if file.size() > max as u64 {
            return Err(LIMIT);
        }
        let mut bytes = Vec::new();
        let declared = file.size();
        (&mut file)
            .take(declared + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| INVALID)?;
        if bytes.len() as u64 != file.size() || (file.is_dir() && !bytes.is_empty()) {
            return Err(INVALID);
        }
        remaining -= bytes.len();
        parts.insert(name, bytes);
    }
    ranges.sort_unstable();
    if ranges.windows(2).any(|p| p[1].0 < p[0].1) {
        return Err(INVALID);
    }
    Ok(parts)
}

/// Replace literal text in the Word body or listed slides, then verify the new package.
pub fn replace(input: &[u8], ext: &str, from: &str, to: &str) -> Result<Edit> {
    if !matches!(ext, "docx" | "pptx") {
        return Err(INVALID);
    }
    if from.trim().is_empty()
        || from == to
        || [from, to].iter().any(|s| {
            s.len() > 512
                || s.chars()
                    .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
        })
    {
        return Err("Use different single-line text up to 512 bytes.");
    }
    let mut expected = unpack(input)?;
    let targets = xml::targets(&expected, ext)?;
    let mut edits = BTreeSet::new();
    let mut count = 0;
    for name in &targets {
        let part = expected.get_mut(name).ok_or(INVALID)?;
        if let Some(updated) = xml::edit(part, ext, from, to, &mut count)? {
            *part = updated;
            edits.insert(name.as_str());
        }
    }
    if count == 0 {
        return Err("No exact matches in supported document text.");
    }
    if expected.values().map(Vec::len).sum::<usize>() > TOTAL {
        return Err(LIMIT);
    }
    let mut source = ZipArchive::new(Cursor::new(input)).map_err(|_| INVALID)?;
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    out.set_raw_comment(source.comment().into());
    for i in 0..source.len() {
        let file = source.by_index(i).map_err(|_| INVALID)?;
        if edits.contains(file.name()) {
            out.start_file(file.name(), file.options())
                .map_err(|_| FAILED)?;
            out.write_all(&expected[file.name()]).map_err(|_| FAILED)?;
        } else {
            out.raw_copy_file(file).map_err(|_| FAILED)?;
        }
    }
    let bytes = out.finish().map_err(|_| FAILED)?.into_inner();
    let actual = unpack(&bytes).map_err(|_| FAILED)?;
    if expected != actual || xml::targets(&actual, ext)? != targets {
        return Err(FAILED);
    }
    Ok(Edit {
        bytes,
        count,
        affected: edits.len(),
    })
}

#[cfg(test)]
mod tests;
