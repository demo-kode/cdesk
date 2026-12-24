//! Explicit per-user terminal setup. Normal board launches never rewrite key bindings.
pub mod appearance;
#[cfg(test)]
mod tests;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, value::RawValue};
use std::{
    collections::HashMap,
    env, fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const KEYS: [&str; 2] = ["ctrl+v", "alt+enter"];
const PROFILE: &str = "Microsoft/Windows Terminal/Fragments/cdesk/cdesk.json";
const LOCATIONS: [&str; 4] = [
    "Packages/Microsoft.WindowsTerminal_8wekyb3d8bbwe/LocalState/settings.json",
    "Packages/Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe/LocalState/settings.json",
    "Microsoft/Windows Terminal/settings.json",
    "Packages/Microsoft.WindowsTerminalCanary_8wekyb3d8bbwe/LocalState/settings.json",
];

// Replace comments, BOM and trailing commas with spaces for serde. Borrowed
// RawValue slices then point at the same byte offsets as the original JSONC.
fn masked(text: &str) -> Result<String> {
    let mut bytes = text.as_bytes().to_vec();
    if text.starts_with('\u{feff}') {
        bytes[..3].fill(b' ');
    }
    let mut i = 0;
    let mut comma = None;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                comma = None;
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                let start = i;
                while i < bytes.len() && !matches!(bytes[i], b'\r' | b'\n') {
                    i += 1;
                }
                bytes[start..i].fill(b' ');
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let end = bytes[i + 2..]
                    .windows(2)
                    .position(|s| s == b"*/")
                    .context("Unclosed Windows Terminal comment")?
                    + i
                    + 4;
                bytes[i..end].fill(b' ');
                i = end;
                continue;
            }
            b',' => comma = Some(i),
            b'}' | b']' => {
                if let Some(pos) = comma.take() {
                    bytes[pos] = b' ';
                }
            }
            b if b.is_ascii_whitespace() => {}
            _ => comma = None,
        }
        i += 1;
    }
    Ok(String::from_utf8(bytes)?)
}

type Object<'a> = HashMap<String, &'a RawValue>;
fn configure(original: &str) -> Result<String> {
    let json = masked(original)?;
    let root: Object = serde_json::from_str(&json)?;
    let offset = |s: &str| s.as_ptr() as usize - json.as_ptr() as usize;
    let mut edits = Vec::new();
    let mut free = [false; 2];
    let mut legacy = false;
    for section in ["actions", "keybindings"] {
        let Some(array) = root.get(section) else {
            continue;
        };
        let entries: Vec<&RawValue> = serde_json::from_str(array.get())?;
        for raw in entries {
            let obj: Object = serde_json::from_str(raw.get())?;
            let Some(keys) = obj.get("keys") else {
                continue;
            };
            let field = if obj.contains_key("command") {
                "command"
            } else {
                "id"
            };
            if section == "actions" && !root.contains_key("keybindings") {
                legacy = true;
            }
            let names = match serde_json::from_str::<Value>(keys.get())? {
                Value::String(s) => vec![s],
                Value::Array(a) => serde_json::from_value(Value::Array(a))?,
                _ => continue,
            };
            let (target, keep): (Vec<_>, Vec<_>) = names
                .into_iter()
                .partition(|k| KEYS.iter().any(|t| t.eq_ignore_ascii_case(k)));
            if target.is_empty() {
                continue;
            }
            let binding = obj.get(field).context("Missing Windows Terminal action")?;
            if binding.get() == "null" || binding.get() == r#""unbound""# || keep.is_empty() {
                for name in &target {
                    for (i, key) in KEYS.iter().enumerate() {
                        free[i] |= key.eq_ignore_ascii_case(name);
                    }
                }
                if !matches!(binding.get(), "null" | r#""unbound""#) {
                    edits.push((
                        offset(binding.get()),
                        binding.get().len(),
                        r#""unbound""#.into(),
                    ));
                }
            } else {
                // A multi-key action still belongs to its other accelerators.
                edits.push((
                    offset(keys.get()),
                    keys.get().len(),
                    serde_json::to_string(&keep)?,
                ));
            }
        }
    }
    let field = if legacy { "command" } else { "id" };
    let section = if legacy { "actions" } else { "keybindings" };
    let missing = KEYS
        .into_iter()
        .zip(free)
        .filter(|(_, found)| !found)
        .map(|(key, _)| format!(r#"{{"{field}": "unbound", "keys": "{key}"}}"#))
        .collect::<Vec<_>>()
        .join(", ");
    if !missing.is_empty() {
        let (pos, value, empty) = if let Some(array) = root.get(section) {
            (
                offset(array.get()) + 1,
                missing,
                array.get()[1..].trim_start().starts_with(']'),
            )
        } else {
            (
                json.find('{').unwrap() + 1,
                format!(r#""{section}": [{missing}]"#),
                root.is_empty(),
            )
        };
        edits.push((pos, 0, if empty { value } else { format!("{value}, ") }));
    }
    let mut result = original.to_owned();
    edits.sort_by_key(|e| e.0);
    for (pos, len, replacement) in edits.into_iter().rev() {
        result.replace_range(pos..pos + len, &replacement);
    }
    Ok(result)
}

fn put(path: &Path, bytes: &[u8], replace: bool) -> Result<()> {
    ensure!(
        !path.is_symlink(),
        "Refusing to replace a link at {}",
        path.display()
    );
    let dir = path.parent().context("Missing installation folder")?;
    fs::create_dir_all(dir)?;
    if path.exists() {
        if fs::read(path)? == bytes {
            return Ok(());
        }
        ensure!(replace, "File already exists at {}", path.display());
    }
    let mut tmp = NamedTempFile::new_in(dir)?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    if replace {
        tmp.persist(path)?;
    } else {
        tmp.persist_noclobber(path)?;
    }
    Ok(())
}

fn terminal(local: &Path, check: bool) -> Result<()> {
    let paths = LOCATIONS.map(|p| local.join(p));
    // An installed Store edition can already have LocalState on first run.
    // Fragments alone also create the unpackaged parent, so don't infer it.
    let path = paths
        .iter()
        .find(|p| p.is_file())
        .or_else(|| {
            paths.iter().find(|p| {
                p.ends_with("LocalState/settings.json") && p.parent().is_some_and(Path::is_dir)
            })
        })
        .context("Install and open Windows Terminal once, then run setup again")?;
    println!("Windows Terminal settings at {}", path.display());
    let old = match fs::read_to_string(path) {
        Ok(contents) => Some(contents),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.into()),
    };
    let new = configure(old.as_deref().unwrap_or("{}"))
        .context("Cannot edit Windows Terminal settings safely")?;
    ensure!(configure(&new)? == new, "Unable to verify shortcut changes");
    let profile = local.join(PROFILE);
    if profile.exists() {
        let fragment: Value = serde_json::from_str(&masked(&fs::read_to_string(&profile)?)?)?;
        ensure!(
            fragment["profiles"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v["name"] == "cdesk-contrast")),
            "An unrelated fragment occupies {}",
            profile.display()
        );
    }
    if check {
        ensure!(
            old.as_ref() == Some(&new) && profile.is_file(),
            "Run cdesk --setup-terminal to set up the cdesk profile and shortcuts"
        );
    } else {
        if !profile.exists() {
            put(&profile, include_bytes!("../windows/cdesk.json"), false)?;
        }
        if let Some(old) = old {
            if old != new {
                let backup = path
                    .with_file_name(format!("settings.json.cdesk-{}.bak", uuid::Uuid::new_v4()));
                put(&backup, old.as_bytes(), false)?;
                println!("Original settings saved at {}", backup.display());
                ensure!(
                    fs::read_to_string(path)? == old,
                    "Settings changed during install. Please retry."
                );
                put(path, new.as_bytes(), true)?;
            }
        } else {
            put(path, new.as_bytes(), false)?;
        }
        ensure!(
            fs::read_to_string(path)? == new,
            "Windows Terminal settings changed. Run cdesk --check-terminal."
        );
    }
    println!("cdesk-contrast ready. Ctrl+V and Alt+Enter pass through in all profiles.");
    Ok(())
}

pub fn run(check: bool) -> Result<()> {
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").context("No LOCALAPPDATA")?);
    terminal(&local, check)?;
    if !check {
        appearance::prepare()?;
    }
    Ok(())
}
