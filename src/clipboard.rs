use crate::data::{ImageLink, private};
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::TempPath;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{read, write};
#[cfg(not(windows))]
mod linux;
#[cfg(not(windows))]
pub use linux::{read, write};

pub(crate) const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_IMAGES: usize = 16;
pub enum Paste {
    Text(String),
    Images(Vec<Vec<u8>>),
    Files(Vec<(String, Vec<u8>)>),
}

/// A file exists while the draft is editable. Only a successful submission
/// retains it. Removing a marker or cancelling the form drops its TempPath.
pub struct DraftImage {
    pub link: ImageLink,
    pub file: TempPath,
    size: usize,
}
impl DraftImage {
    pub fn end(&self) -> usize {
        self.link.start + self.link.label.len()
    }
    fn stage(home: &Path, data: &[u8], name: Option<String>) -> Result<Self> {
        ensure!(data.len() <= MAX_BYTES, "File exceeds 32 MiB");
        let (ext, mime) = if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            (".png", "image/png")
        } else if data.starts_with(b"\xff\xd8\xff") {
            (".jpg", "image/jpeg")
        } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
            (".gif", "image/gif")
        } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
            (".webp", "image/webp")
        } else if name.is_some() {
            if !data.contains(&0) && std::str::from_utf8(data).is_ok() {
                (".txt", "text/plain")
            } else {
                (".bin", "application/octet-stream")
            }
        } else {
            bail!("Paste a PNG, JPEG, GIF or WebP image")
        };
        let image = mime.starts_with("image/");
        // Preserve a displayable document's extension on the staged copy so
        // Ctrl+click can use the same viewer as a link in an agent message.
        let viewer = name
            .as_deref()
            .filter(|_| !image)
            .and_then(|name| crate::file_view::viewer_extension(Path::new(name)))
            .map(|ext| format!(".{ext}"));
        let dir = home.join("attachments");
        private(&dir)?;
        let mut tmp = tempfile::Builder::new()
            .prefix(if image { "image-" } else { "file-" })
            .suffix(viewer.as_deref().unwrap_or(ext))
            .tempfile_in(&dir)?;
        tmp.write_all(data)?;
        let file = tmp.into_temp_path();
        let link = ImageLink {
            start: 0,
            label: String::new(),
            path: file.to_path_buf(),
            mime: mime.into(),
            filename: if image { None } else { name },
        };
        Ok(Self {
            file,
            link,
            size: data.len(),
        })
    }
}

pub fn stage_attachments(
    home: &Path,
    paste: Paste,
    existing: &[DraftImage],
) -> Result<Vec<DraftImage>> {
    let bytes: Vec<_> = match paste {
        Paste::Images(images) => images.into_iter().map(|data| (None, data)).collect(),
        Paste::Files(files) => files
            .into_iter()
            .map(|(name, data)| (Some(name), data))
            .collect(),
        Paste::Text(_) => bail!("Expected file attachments"),
    };
    ensure!(
        !bytes.is_empty() && bytes.len() + existing.len() <= MAX_IMAGES,
        "Attach up to {MAX_IMAGES} files per message"
    );
    ensure!(
        existing.iter().map(|img| img.size).sum::<usize>()
            + bytes.iter().map(|(_, data)| data.len()).sum::<usize>()
            <= MAX_BYTES,
        "Attachments in one message cannot exceed 32 MiB"
    );
    bytes
        .into_iter()
        .map(|(name, b)| DraftImage::stage(home, &b, name))
        .collect()
}

// Only explicit file selections and whole terminal drop events enter here.
pub(crate) fn files(paths: Vec<PathBuf>) -> Result<Paste> {
    ensure!(
        !paths.is_empty() && paths.len() <= MAX_IMAGES,
        "Select up to {MAX_IMAGES} files"
    );
    let mut files = Vec::new();
    let mut remaining = MAX_BYTES;
    for path in paths {
        ensure!(
            path.is_absolute() && !crate::vcs::linked(&path) && path.is_file(),
            "Select regular local files"
        );
        let name = path
            .file_name()
            .context("Missing filename")?
            .to_string_lossy()
            .into_owned();
        let mut data = Vec::new();
        std::fs::File::open(&path)?
            .take(remaining as u64 + 1)
            .read_to_end(&mut data)?;
        remaining = remaining
            .checked_sub(data.len())
            .context("File selection exceeds 32 MiB")?;
        files.push((name, data));
    }
    Ok(Paste::Files(files))
}
