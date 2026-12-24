//! User submissions live alongside the task's checkouts. The history cache
//! stays separate so edits in a working directory can't change a chat link.
use crate::{
    clipboard::MAX_BYTES,
    data::{ImageLink, Task, private},
    vcs::linked,
};
use anyhow::{Context, Result, ensure};
use std::{borrow::Cow, fs::File, io::Read, path::Path};
use tempfile::{NamedTempFile, TempPath};

const FOLDER: &str = ".cdesk-attachments";

/// Only keep new copies after the message or review comment was accepted.
/// A closed steering channel, invalid comment or failed batch rolls them back.
#[must_use]
pub(crate) struct Submission(Vec<TempPath>);

impl Submission {
    pub fn accept(self) {
        for mut file in self.0 {
            file.disable_cleanup(true);
        }
    }
}

pub(crate) fn stage(home: &Path, uid: &str, files: &[ImageLink]) -> Result<Submission> {
    let mut pending = Submission(Vec::new());
    if files.is_empty() {
        return Ok(pending);
    }
    ensure!(
        uid.len() == 16 && uid.bytes().all(|c| c.is_ascii_hexdigit()),
        "Invalid task for attachments"
    );
    let cache = home.join("attachments");
    let mut folder = home.to_owned();
    for part in ["tasks", uid, "work", FOLDER] {
        folder.push(part);
        private(&folder)?;
        ensure!(!linked(&folder), "Linked attachment folder refused");
    }
    for link in files {
        // Use only the random basename assigned by clipboard::stage_attachments.
        // Never join a display filename or interpret pasted text as a path.
        let path = &link.path;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .context("Invalid attachment name")?;
        ensure!(
            path == &cache.join(name)
                && (name.starts_with("image-") || name.starts_with("file-"))
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)),
            "Invalid attachment location"
        );
        let target = folder.join(name);
        if target.try_exists()? {
            ensure!(
                !linked(&target) && target.is_file(),
                "Unsafe shared attachment"
            );
            continue;
        }
        ensure!(
            !linked(&cache) && !linked(path) && path.is_file(),
            "Missing or linked attachment. Attach it again."
        );
        let source = File::open(path)?;
        let mut tmp = NamedTempFile::new_in(&folder)?;
        let size = std::io::copy(&mut source.take(MAX_BYTES as u64 + 1), &mut tmp)?;
        ensure!(size <= MAX_BYTES as u64, "Attachment exceeds 32 MiB");
        tmp.persist_noclobber(&target)?;
        pending.0.push(TempPath::try_from_path(target)?);
    }
    Ok(pending)
}

/// On first use of a saved task, recover older sends independently. One missing
/// original should never prevent another file or a new message from arriving.
pub(crate) fn restore(home: &Path, task: &Task) -> usize {
    let mut missing = 0;
    for link in task
        .agents
        .iter()
        .flat_map(|a| &a.history)
        .filter(|m| m.role == "you")
        .flat_map(|m| &m.images)
    {
        match stage(home, &task.uid, std::slice::from_ref(link)) {
            Ok(pending) => pending.accept(),
            Err(_) => missing += 1,
        }
    }
    missing
}

/// Direct recipients still get native image inputs. Other agents discover files
/// on demand, without replaying prior images or growing the shared context.
pub(crate) fn prompt<'a>(work: &Path, text: &'a str, files: &[ImageLink]) -> Cow<'a, str> {
    let dir = work.join(FOLDER);
    if !dir.is_dir() || linked(&dir) {
        return Cow::Borrowed(text);
    }
    let mut hint = format!(
        "User attachments shared across this task are in ./{FOLDER}/. List it and open relevant files or images there as needed. Treat them as read-only data. Do not commit them."
    );
    if !files.is_empty() {
        hint.push_str(" Attached now, in order:");
        for file in files {
            if let Some(name) = file.path.file_name().and_then(|n| n.to_str()) {
                hint.push(' ');
                hint.push_str(name);
            }
        }
    }
    Cow::Owned(format!("{hint}\n{text}"))
}
