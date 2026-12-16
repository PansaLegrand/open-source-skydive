//! Never open a source or existing destination for write. The final name is
//! published only by the holder of a one-use permit issued by the host.
use super::{office, request::safe_name, ActionPermit, Answer, Request};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};
use zip::{write::SimpleFileOptions, ZipWriter};

const MAX: u64 = 16 * 1024 * 1024;
const SOURCE: &str = "Choose a regular .docx or .pptx file, up to 16 MB.";
const STALE: &str = "The source changed after review. Choose it again to see the new matches.";
const FOLDER: &str = "Choose a writable folder on this computer.";
const EXISTS: &str =
    "A file with that name already exists. Nothing was replaced. Choose a different folder.";
const CREATE: &str = "Could not prepare a new document.";
pub(super) const STOPPED: &str = "Document request expired or stopped. No copy was saved.";

#[derive(Serialize)]
pub(crate) struct Review {
    pub name: String,
    pub count: usize,
    pub affected: usize,
    pub kind: &'static str,
}

struct Source {
    path: PathBuf,
    digest: [u8; 32],
}

pub(super) struct Output {
    source: Option<Source>,
    pub name: String,
    bytes: Vec<u8>,
}

pub(super) struct WriteCopy {
    folder: PathBuf,
    output: Output,
}

pub(super) enum Outcome {
    Saved(String),
    Refused(&'static str),
    Unknown,
}

fn existing(path: &Path, directory: bool) -> Answer<fs::Metadata> {
    let error = if directory { FOLDER } else { SOURCE };
    if !path.is_absolute() {
        return Err(error);
    }
    let meta = fs::symlink_metadata(path).map_err(|_| error)?;
    if meta.is_symlink()
        || if directory {
            !meta.is_dir()
        } else {
            !meta.is_file() || meta.len() > MAX
        }
    {
        return Err(error);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(error);
        }
    }
    Ok(meta)
}

fn read(path: &Path) -> Answer<Vec<u8>> {
    existing(path, false)?;
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let file = opts.open(path).map_err(|_| SOURCE)?;
    let meta = file.metadata().map_err(|_| SOURCE)?;
    if !meta.is_file() || meta.len() > MAX {
        return Err(SOURCE);
    }
    let mut data = Vec::with_capacity(meta.len() as usize);
    file.take(MAX + 1)
        .read_to_end(&mut data)
        .map_err(|_| SOURCE)?;
    if data.len() as u64 != meta.len() {
        return Err(STALE);
    }
    Ok(data)
}

fn docx(title: Option<&str>, body: &str) -> Answer<Vec<u8>> {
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
        xml.push_str(r#"</w:t></w:r></w:p><w:p><w:pPr><w:spacing w:line="320" w:lineRule="auto"/></w:pPr><w:r><w:rPr><w:sz w:val="24"/></w:rPr><w:t xml:space="preserve">"#);
        xml.push_str(&quick_xml::escape::escape(body));
        xml.push_str("</w:t></w:r></w:p>");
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

impl Output {
    pub fn create(title: Option<&str>, body: &str) -> Answer<Self> {
        let stem = title.unwrap_or("Untitled");
        if !safe_name(stem) {
            return Err(CREATE);
        }
        Ok(Self {
            source: None,
            name: format!("{stem}.docx"),
            bytes: docx(title, body)?,
        })
    }

    pub fn prepare(request: Request, path: PathBuf) -> Answer<(Self, Review)> {
        let Request::Replace {
            from,
            to,
            kind: expected,
        } = request
        else {
            return Err(SOURCE);
        };
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| safe_name(n))
            .ok_or(SOURCE)?;
        let (stem, suffix) = name.rsplit_once('.').ok_or(SOURCE)?;
        let kind = match suffix.to_ascii_lowercase().as_str() {
            "pptx" => "pptx",
            "docx" => "docx",
            _ => return Err(SOURCE),
        };
        if expected.is_some_and(|wanted| wanted != kind) {
            return Err("Choose the requested file type. No copy was saved.");
        }
        let bytes = read(&path)?;
        let edited = office::replace(&bytes, kind, &from, &to)?;
        let review = Review {
            name: name.to_owned(),
            count: edited.count,
            affected: edited.affected,
            kind,
        };
        let copy = Self {
            name: format!("{stem}-edited.{kind}"),
            source: Some(Source {
                path,
                digest: Sha256::digest(&bytes).into(),
            }),
            bytes: edited.bytes,
        };
        Ok((copy, review))
    }

    fn unchanged(&self) -> Answer<()> {
        if let Some(source) = &self.source {
            let current = read(&source.path).map_err(|_| STALE)?;
            let hash: [u8; 32] = Sha256::digest(&current).into();
            if hash != source.digest {
                return Err(STALE);
            }
        }
        Ok(())
    }

    pub fn bind(self, folder: PathBuf) -> Answer<WriteCopy> {
        existing(&folder, true)?;
        self.unchanged()?;
        let folder = folder.canonicalize().map_err(|_| FOLDER)?;
        if folder.join(&self.name).try_exists().map_err(|_| FOLDER)? {
            return Err(EXISTS);
        }
        Ok(WriteCopy {
            folder,
            output: self,
        })
    }
}

impl WriteCopy {
    pub fn target(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        self.folder.hash(&mut hash);
        self.output.name.hash(&mut hash);
        hash.finish()
    }
    pub fn publish(permit: ActionPermit<Self>, current: impl Fn() -> bool) -> Outcome {
        let Self { folder, output } = permit.into_operation();
        let final_path = folder.join(&output.name);
        let save = || -> Answer<()> {
            if !current() {
                return Err(STOPPED);
            }
            existing(&folder, true)?;
            let mut staged = tempfile::Builder::new()
                .prefix(".skydive-")
                .tempfile_in(&folder)
                .map_err(|_| FOLDER)?;
            staged.write_all(&output.bytes).map_err(|_| FOLDER)?;
            staged.as_file().sync_all().map_err(|_| FOLDER)?;
            output.unchanged()?;
            if !current() {
                return Err(STOPPED);
            }
            staged.persist_noclobber(&final_path).map_err(|e| {
                if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                    EXISTS
                } else {
                    FOLDER
                }
            })?;
            Ok(())
        };
        if let Err(reason) = save() {
            return Outcome::Refused(reason);
        }
        if read(&final_path).is_ok_and(|data| data == output.bytes) && output.unchanged().is_ok() {
            Outcome::Saved(output.name)
        } else {
            Outcome::Unknown
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skydive_controller::{Controller, Mode, View};
    use std::cell::Cell;

    fn permit(folder: &Path) -> ActionPermit<WriteCopy> {
        let op = Output::create(None, "")
            .unwrap()
            .bind(folder.to_owned())
            .unwrap();
        let view = View {
            window: 0,
            revision: 1,
            target: op.target(),
        };
        let mut c = Controller::default();
        let grant = c.arm_action(1, Mode::Act, view, 1, op).unwrap();
        c.authorize(grant, view).unwrap()
    }

    #[test]
    fn stop_after_staging_releases_temporary_file_without_publishing() {
        let folder = tempfile::tempdir().unwrap();
        let alive = Cell::new(true);
        let receipt = WriteCopy::publish(permit(folder.path()), || alive.replace(false));
        assert!(matches!(receipt, Outcome::Refused(STOPPED)));
        assert!(fs::read_dir(folder.path()).unwrap().next().is_none());
    }

    #[test]
    fn late_destination_collision_preserves_the_competing_file() {
        let folder = tempfile::tempdir().unwrap();
        let destination = folder.path().join("Untitled.docx");
        let ticket = permit(folder.path());
        fs::write(&destination, b"existing work").unwrap();
        assert!(matches!(
            WriteCopy::publish(ticket, || true),
            Outcome::Refused(_)
        ));
        assert_eq!(fs::read(&destination).unwrap(), b"existing work");
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }
}
