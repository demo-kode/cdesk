//! Only the cdesk fragment owns its appearance. Never replace the user's
//! Terminal settings just to switch fonts.
use super::{LOCATIONS, PROFILE, masked, put};
use anyhow::{Context, Result, ensure};
use cdesk::appearance::{Appearance, Font};
use serde_json::Value;
use std::{
    env, fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    time::SystemTime,
};
use windows_sys::{
    Win32::{
        Graphics::Gdi::AddFontResourceExW,
        System::Registry::{
            HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_SZ, RegGetValueW,
            RegSetKeyValueW,
        },
        UI::WindowsAndMessaging::{HWND_BROADCAST, SendNotifyMessageW, WM_FONTCHANGE},
    },
    core::w,
};

const FONTS: *const u16 = w!(r"Software\Microsoft\Windows NT\CurrentVersion\Fonts");

fn register_fonts(local: &Path) -> Result<()> {
    let dir = local.join(r"Microsoft\Windows\Fonts");
    let mut added = false;
    for (face, filename, data) in [
        (
            "Departure Mono",
            "DepartureMono-Regular.otf",
            include_bytes!("../../fonts/DepartureMono-Regular.otf").as_slice(),
        ),
        (
            "IBM Plex Mono",
            "IBMPlexMono-Regular.ttf",
            include_bytes!("../../fonts/IBMPlexMono-Regular.ttf"),
        ),
        (
            "IBM Plex Mono Bold",
            "IBMPlexMono-Bold.ttf",
            include_bytes!("../../fonts/IBMPlexMono-Bold.ttf"),
        ),
        (
            "VT323",
            "VT323-Regular.ttf",
            include_bytes!("../../fonts/VT323-Regular.ttf"),
        ),
        (
            "JetBrains Mono",
            "JetBrainsMono-Variable.ttf",
            include_bytes!("../../fonts/JetBrainsMono-Variable.ttf"),
        ),
        (
            "Space Mono",
            "SpaceMono-Regular.ttf",
            include_bytes!("../../fonts/SpaceMono-Regular.ttf"),
        ),
        (
            "Space Mono Bold",
            "SpaceMono-Bold.ttf",
            include_bytes!("../../fonts/SpaceMono-Bold.ttf"),
        ),
        (
            "Fira Mono",
            "FiraMono-Regular.ttf",
            include_bytes!("../../fonts/FiraMono-Regular.ttf"),
        ),
        (
            "Fira Mono Bold",
            "FiraMono-Bold.ttf",
            include_bytes!("../../fonts/FiraMono-Bold.ttf"),
        ),
    ] {
        let name: Vec<u16> = format!("{face} (TrueType)\0").encode_utf16().collect();
        // Leave existing per-machine and personal installations alone.
        if [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
            .into_iter()
            .any(|key| unsafe {
                RegGetValueW(
                    key,
                    FONTS,
                    name.as_ptr(),
                    RRF_RT_REG_SZ,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                ) == 0
            })
        {
            continue;
        }
        let path = dir.join(format!("cdesk-{filename}"));
        put(&path, data, false)?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // Both strings are NUL-terminated and remain alive through each call.
        unsafe {
            ensure!(
                AddFontResourceExW(wide.as_ptr(), 0, null()) > 0,
                "Could not load {face}"
            );
            let status = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                FONTS,
                name.as_ptr(),
                REG_SZ,
                wide.as_ptr().cast(),
                (wide.len() * 2) as u32,
            );
            ensure!(status == 0, "Could not register {face} ({status})");
        }
        added = true;
    }
    if added {
        unsafe {
            SendNotifyMessageW(HWND_BROADCAST, WM_FONTCHANGE, 0, 0);
        }
    }
    Ok(())
}

fn local() -> Result<PathBuf> {
    Ok(PathBuf::from(
        env::var_os("LOCALAPPDATA").context("No LOCALAPPDATA")?,
    ))
}
pub fn prepare() -> Result<()> {
    apply(crate::terminal_appearance::saved()?, None)
}
pub fn apply(prefs: Appearance, last: Option<Appearance>) -> Result<()> {
    let local = local()?;
    if last.is_none() {
        register_fonts(&local)?;
    }
    update(&local, prefs)
}
fn update(local: &Path, prefs: Appearance) -> Result<()> {
    let file = local.join(PROFILE);
    let old = match fs::read_to_string(&file) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let original = old
        .as_deref()
        .unwrap_or(include_str!("../../windows/cdesk.json"));
    let mut fragment: Value = serde_json::from_str(&masked(original)?)?;
    let profile = fragment["profiles"]
        .as_array_mut()
        .and_then(|profiles| profiles.iter_mut().find(|p| p["name"] == "cdesk-contrast"))
        .context("Missing cdesk-contrast profile")?;
    let before = profile.clone();
    ensure!(
        profile["font"].is_null() || profile["font"].is_object(),
        "Invalid profile font"
    );
    profile["font"]["face"] = format!("{}, Cascadia Mono", prefs.font.name()).into();
    profile["font"]["size"] = match prefs.font {
        Font::DepartureMono => 16.5.into(),
        Font::Vt323 => 21.into(),
        _ => 16.into(),
    };
    let s = prefs.scheme;
    for (field, color) in [
        ("background", s.background()),
        ("foreground", s.foreground()),
        ("selectionBackground", s.selection()),
        ("cursorColor", s.accent()),
        ("tabColor", s.selection()),
    ] {
        profile[field] = format!("#{color:06X}").into();
    }
    if old.is_some() && *profile == before {
        return Ok(());
    }
    if let Some(old) = &old {
        let backup = file.with_extension("json.before-appearance.bak");
        if !backup.exists() {
            put(&backup, old.as_bytes(), false)?;
        }
        ensure!(
            fs::read_to_string(&file)? == *old,
            "Profile changed during update"
        );
    }
    put(&file, &serde_json::to_vec_pretty(&fragment)?, old.is_some())?;
    // Terminal watches its settings file, but not every fragment directory.
    // Signal a refresh without changing any bytes or key bindings.
    if let Some(path) = LOCATIONS
        .map(|p| local.join(p))
        .into_iter()
        .find(|p| p.is_file() && !p.is_symlink())
    {
        fs::OpenOptions::new()
            .write(true)
            .open(path)?
            .set_modified(SystemTime::now())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cdesk::appearance::Scheme;
    #[test]
    fn update_is_scoped_and_preserves_terminal_settings() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let local = tmp.path();
        let settings = local.join(LOCATIONS[0]);
        let json = b"{ // unchanged\n \"profiles\":{}, }";
        put(&settings, json, false)?;
        let file = local.join(PROFILE);
        update(local, Appearance::default())?;
        let initial = fs::read(&file)?;
        update(
            local,
            Appearance {
                scheme: Scheme::Cobalt,
                font: Font::SpaceMono,
            },
        )?;
        let changed: Value = serde_json::from_slice(&fs::read(&file)?)?;
        let p = &changed["profiles"][0];
        assert_eq!(p["font"]["face"], "Space Mono, Cascadia Mono");
        assert_eq!(p["background"], "#101B61");
        assert_eq!(p["font"]["features"]["liga"], 0);
        assert_eq!(
            fs::read(file.with_extension("json.before-appearance.bak"))?,
            initial
        );
        assert_eq!(fs::read(&settings)?, json);
        put(&file, br#"{"profiles":[{"name":"unrelated"}]}"#, true)?;
        assert!(update(local, Appearance::default()).is_err());
        Ok(())
    }
}
