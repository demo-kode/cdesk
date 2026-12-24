//! Only cdesk's app-server children get this home. The desktop app owns sign-in.
use crate::{
    data::{Provider, private},
    vcs::linked,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env, fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::Command,
};

fn desktop_home() -> Result<PathBuf> {
    let root = env::var_os("CODEX_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| env::home_dir().map(|home| home.join(".codex")))
        .context("Cannot locate your Codex home")?;
    Ok(std::path::absolute(root)?)
}

fn shared_file(home: &Path, name: &str) -> Result<()> {
    let dest = home.join(name);
    let target = Path::new("..").join(name);
    if let Err(e) = fs::symlink_metadata(&dest) {
        if e.kind() != ErrorKind::NotFound {
            return Err(e.into());
        }
        #[cfg(windows)]
        let result = std::os::windows::fs::symlink_file(&target, &dest);
        #[cfg(unix)]
        let result = std::os::unix::fs::symlink(&target, &dest);
        // Concurrent agents may both be opening their first session.
        if let Err(e) = result
            && e.kind() != ErrorKind::AlreadyExists
        {
            return Err(e).with_context(|| format!(
                "Cannot link Codex {name}. File symlinks are required for one sign-in. On Windows, enable Developer Mode"
            ));
        }
    }
    ensure!(
        fs::read_link(&dest).is_ok_and(|path| path == target),
        "Unexpected file at {}. Refusing to replace it or use a different Codex login",
        dest.display()
    );
    Ok(())
}

fn profile(root: &Path) -> Result<PathBuf> {
    let home = root.join("cdesk");
    private(&home)?;
    ensure!(!linked(&home), "Linked cdesk Codex home");
    // Codex resolves symlinks during atomic credential replacement. Never
    // snapshot auth.json or create a hard link with a stale refresh token.
    if !root.join("auth.json").is_file() {
        bail!(
            "cdesk needs a file-based Codex login. Check your Codex credential storage and run codex login."
        );
    }
    shared_file(&home, "auth.json")?;
    shared_file(&home, "auth.lock")?;
    if root.join("config.toml").is_file() {
        // Retain the user's model, sandbox and approval configuration.
        shared_file(&home, "config.toml")?;
    }
    Ok(home)
}

pub(crate) fn configure(cmd: &mut Command, p: &Provider, state: &Path) -> Result<()> {
    let exe = Path::new(&p.cli)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    let home = if p.url.is_empty()
        && ["codex", "codex.exe", "codex.cmd"]
            .iter()
            .any(|name| exe.eq_ignore_ascii_case(name))
    {
        profile(&desktop_home()?)?
    } else {
        // API connections use their own keys. Do not give a custom CLI or
        // endpoint our subscription's sign-in link.
        let dir = std::path::absolute(state)?.join("codex-providers");
        private(&dir)?;
        ensure!(!linked(&dir), "Linked provider directory");
        let home = dir.join(crate::secrets::key_id(p));
        private(&home)?;
        home
    };
    isolate(cmd, &home)
}

fn isolate(cmd: &mut Command, home: &Path) -> Result<()> {
    ensure!(!linked(home), "Linked Codex profile");
    for directory in ["sessions", "archived_sessions"] {
        let path = home.join(directory);
        private(&path)?;
        ensure!(!linked(&path), "Linked Codex history directory");
    }
    // Keep the index and the rollout files together even if the parent
    // terminal or the user's configuration overrides sqlite_home.
    cmd.env("CODEX_HOME", home)
        .env_remove("CODEX_SQLITE_HOME")
        .env_remove("CODEX_THREAD_ID")
        .env_remove("CODEX_SESSION_ID")
        .env_remove("CODEX_INTERNAL_ORIGINATOR_OVERRIDE")
        .arg("-c")
        .arg(format!("sqlite_home={}", serde_json::to_string(home)?));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn child_home(cmd: &Command) -> PathBuf {
        cmd.get_envs()
            .find(|(k, _)| *k == "CODEX_HOME")
            .unwrap()
            .1
            .unwrap()
            .into()
    }

    #[test]
    fn login_follows_rotation_while_history_is_separate() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        fs::write(root.join("auth.json"), "first test login")?;
        fs::write(root.join("config.toml"), "mock settings")?;
        let history = root.join("sessions");
        fs::create_dir(&history)?;
        fs::write(history.join("desktop"), "one")?;
        let home = profile(root)?;
        let mut cmd = Command::new("codex");
        isolate(&mut cmd, &home)?;
        assert_eq!(home, profile(root)?);
        assert!(home.join("auth.json").is_symlink());
        assert_eq!(
            fs::read_to_string(home.join("config.toml"))?,
            "mock settings"
        );
        fs::write(root.join("new"), "second test login")?;
        fs::rename(root.join("new"), root.join("auth.json"))?;
        assert_eq!(
            fs::read_to_string(home.join("auth.json"))?,
            "second test login"
        );
        assert_eq!(fs::read_dir(home.join("sessions"))?.count(), 0);
        fs::write(home.join("sessions/agent"), "two")?;
        assert_eq!(fs::read_dir(history)?.count(), 1);
        assert_eq!(child_home(&cmd), home);
        assert!(
            cmd.get_envs()
                .any(|(k, v)| k == "CODEX_SQLITE_HOME" && v.is_none())
        );
        let sqlite = format!("sqlite_home={}", serde_json::to_string(&home)?);
        assert!(
            cmd.get_args()
                .any(|arg| arg == std::ffi::OsStr::new(&sqlite))
        );
        Ok(())
    }

    #[test]
    fn conflicting_login_is_never_overwritten_or_used() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        assert!(profile(root).is_err());
        fs::write(root.join("auth.json"), "desktop")?;
        fs::write(root.join("cdesk/auth.json"), "unexpected")?;
        assert!(profile(root).is_err());
        assert_eq!(
            fs::read_to_string(root.join("cdesk/auth.json"))?,
            "unexpected"
        );
        assert_eq!(fs::read_to_string(root.join("auth.json"))?, "desktop");
        Ok(())
    }

    #[test]
    fn api_profiles_have_no_subscription_link_and_do_not_collide() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut p = Provider {
            cli: "codex".into(),
            ..Default::default()
        };
        let mut paths = Vec::new();
        for host in ["a.invalid", "b.invalid"] {
            p.url = format!("https://{host}");
            let mut cmd = Command::new("codex");
            configure(&mut cmd, &p, dir.path())?;
            let path = child_home(&cmd);
            assert!(path.starts_with(dir.path()));
            assert!(path.join("sessions").is_dir());
            assert!(path.join("auth.json").symlink_metadata().is_err());
            paths.push(path);
        }
        assert_ne!(paths[0], paths[1]);
        Ok(())
    }
}
