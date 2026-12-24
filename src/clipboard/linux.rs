use super::{MAX_BYTES, Paste, files};
use anyhow::{Context, Result, ensure};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
};

fn get(tool: &str, args: &[&str]) -> Result<Vec<u8>> {
    let mut child = Command::new(tool)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| {
            format!("Install {tool} for image paste, or use terminal paste for text")
        })?;
    let mut data = Vec::new();
    let read = child
        .stdout
        .take()
        .unwrap()
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut data);
    if read.is_err() || data.len() > MAX_BYTES {
        let _ = child.kill();
    }
    let status = child.wait()?;
    read?;
    ensure!(data.len() <= MAX_BYTES, "Clipboard exceeds 32 MiB");
    ensure!(status.success(), "Cannot read clipboard with {tool}");
    Ok(data)
}

pub fn write(text: &str) -> Result<()> {
    ensure!(text.len() <= MAX_BYTES, "Selection exceeds 32 MiB");
    let (tool, args): (&str, &[&str]) = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        ("wl-copy", &["--type", "text/plain;charset=utf-8"])
    } else {
        (
            "xclip",
            &["-selection", "clipboard", "-in", "-target", "UTF8_STRING"],
        )
    };
    let mut child = Command::new(tool)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("Install {tool} to copy text"))?;
    let result = child.stdin.take().unwrap().write_all(text.as_bytes());
    let status = child.wait()?;
    result?;
    ensure!(status.success(), "Cannot copy text with {tool}");
    Ok(())
}

pub fn read() -> Result<Paste> {
    let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let targets = if wayland {
        get("wl-paste", &["--list-types"])
    } else {
        get(
            "xclip",
            &["-selection", "clipboard", "-out", "-target", "TARGETS"],
        )
    };
    let types = String::from_utf8(targets?)?;
    let mime = [
        "image/png",
        "image/jpeg",
        "image/webp",
        "image/gif",
        "text/uri-list",
        "text/plain;charset=utf-8",
        "UTF8_STRING",
        "text/plain",
        "STRING",
    ]
    .into_iter()
    .find(|kind| types.lines().any(|line| line.trim() == *kind))
    .context("Copy an image or text first")?;
    let data = if wayland {
        get("wl-paste", &["--no-newline", "--type", mime])?
    } else {
        get(
            "xclip",
            &["-selection", "clipboard", "-out", "-target", mime],
        )?
    };
    if mime.starts_with("image/") {
        return Ok(Paste::Images(vec![data]));
    }
    let text = String::from_utf8(data)?;
    if mime == "text/uri-list" {
        let paths = text
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| url::Url::parse(line).ok()?.to_file_path().ok())
            .collect::<Option<Vec<_>>>();
        if let Some(paths) = paths
            && !paths.is_empty()
        {
            return files(paths);
        }
    }
    Ok(Paste::Text(text))
}
