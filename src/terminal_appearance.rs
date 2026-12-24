//! Truecolor belongs to the renderer. Font changes belong to the dedicated
//! terminal profile and should never affect a generic shell profile.
use anyhow::Result;
use cdesk::{app::App, appearance::Appearance};
use std::env;
#[cfg(windows)]
use std::fs;

#[cfg(windows)]
pub fn saved() -> Result<Appearance> {
    #[derive(serde::Deserialize)]
    struct Preferences {
        #[serde(default)]
        appearance: Appearance,
    }
    match fs::read(cdesk::data::home()?.join("settings.json")) {
        Ok(bytes) => Ok(serde_json::from_slice::<Preferences>(&bytes)?.appearance),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Appearance::default()),
        Err(e) => Err(e.into()),
    }
}

#[cfg(windows)]
fn dedicated() -> bool {
    env::var("WT_PROFILE_ID").is_ok_and(|id| {
        id.trim_matches(['{', '}'])
            .eq_ignore_ascii_case("c26fa032-4832-51c2-927e-8f60f33a0966")
    })
}
#[cfg(windows)]
use crate::windows_install::appearance::apply;

#[cfg(not(windows))]
fn dedicated() -> bool {
    env::var("CDESK_GNOME_PROFILE").as_deref() == Ok("1")
}
#[cfg(not(windows))]
fn apply(prefs: Appearance, last: Option<Appearance>) -> Result<()> {
    const PROFILE: &str = "org.gnome.Terminal.Legacy.Profile:/org/gnome/terminal/legacy/profiles:/:0daae87f-8dac-44ca-a0d3-4602b5214c8d/";
    let size = if prefs.font == cdesk::appearance::Font::Vt323 {
        18
    } else {
        14
    };
    for (key, value) in [
        ("font", format!("{} {size}", prefs.font.name())),
        (
            "background-color",
            format!("#{:06X}", prefs.scheme.background()),
        ),
        (
            "foreground-color",
            format!("#{:06X}", prefs.scheme.foreground()),
        ),
    ] {
        if last.is_some_and(|prev| {
            if key == "font" {
                prev.font == prefs.font
            } else {
                prev.scheme == prefs.scheme
            }
        }) {
            continue;
        }
        let result = std::process::Command::new("gsettings")
            .args(["set", PROFILE, key, &format!("'{value}'")])
            .output()?;
        anyhow::ensure!(result.status.success(), "Could not set {key}");
    }
    Ok(())
}

pub struct Live {
    enabled: bool,
    last: Option<Appearance>,
}
impl Live {
    pub fn new(app: &mut App) -> Self {
        let mut live = Self {
            enabled: dedicated(),
            last: None,
        };
        live.sync(app);
        live
    }
    pub fn sync(&mut self, app: &mut App) {
        let prefs = app.cfg.appearance;
        if self.last == Some(prefs) {
            return;
        }
        app.font_notice = if !self.enabled {
            if cfg!(windows) {
                "Use cdesk.cmd for live fonts"
            } else {
                "Use cdesk-gnome for live fonts"
            }
        } else if apply(prefs, self.last).is_err() {
            "Font unavailable. Check the cdesk profile."
        } else {
            ""
        }
        .into();
        self.last = Some(prefs);
    }
}
