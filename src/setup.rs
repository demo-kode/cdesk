//! First-run CLI discovery. Only an explicit selection starts a process.
use crate::{
    data::{Model, Provider, Settings},
    engine,
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

pub struct Candidate {
    pub index: usize,
    pub provider: Provider,
    pub path: Option<PathBuf>,
}

pub enum Stage {
    Choose,
    Checking(String),
    SignIn,
    Ready,
    Error(String),
}

pub struct Setup {
    pub choices: Vec<Candidate>,
    pub stage: Stage,
    pub from_connection: Option<usize>,
}

impl Setup {
    pub fn new(cfg: &Settings, from_connection: Option<usize>) -> Self {
        let choices = cfg
            .providers
            .iter()
            .enumerate()
            .filter(|(_, p)| p.url.is_empty())
            .map(|(index, provider)| Candidate {
                index,
                path: locate(&provider.cli),
                provider: provider.clone(),
            })
            .collect();
        Self {
            choices,
            stage: Stage::Choose,
            from_connection,
        }
    }

    pub fn initial(&self) -> usize {
        self.choices
            .iter()
            .position(|c| Some(c.index) == self.from_connection)
            .or_else(|| self.choices.iter().position(|c| c.path.is_some()))
            .unwrap_or(0)
    }
}

impl Candidate {
    pub fn install_url(&self) -> &'static str {
        if self.provider.claude {
            "https://code.claude.com/docs/en/setup"
        } else {
            "https://developers.openai.com/codex/cli/"
        }
    }

    pub fn edit(&mut self, value: &str) -> Result<()> {
        let value = value.trim_matches('"');
        ensure!(
            !value.is_empty() && !value.chars().any(char::is_control),
            "Enter a CLI name or full path"
        );
        let path = Path::new(value);
        ensure!(
            path.is_absolute() || (path.components().count() == 1 && !value.contains(['/', '\\'])),
            "Use an absolute path or a command on PATH"
        );
        self.provider.cli = value.into();
        self.path = locate(value);
        Ok(())
    }

    pub fn command(&self) -> Result<Provider> {
        let mut p = self.provider.clone();
        let path = self
            .path
            .as_ref()
            .context("Install the CLI or edit its path")?;
        let executable = path.to_str().context("CLI path must be valid text")?;
        // Run exactly the executable displayed to the user.
        p.cli = executable.into();
        Ok(p)
    }
}

fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(windows)]
    {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("cmd"))
    }
}

pub fn locate(cli: &str) -> Option<PathBuf> {
    let path = Path::new(cli);
    if path.is_absolute() {
        return executable(path).then(|| path.to_owned());
    }
    if path.components().count() != 1 || cli.contains(['/', '\\']) {
        return None;
    }
    // Do not implicitly search the current project or relative PATH entries.
    let mut dirs: Vec<_> = env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    if let Some(user) = env::home_dir() {
        dirs.push(user.join(".local/bin"));
    }
    #[cfg(windows)]
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        dirs.push(PathBuf::from(local).join("Programs/OpenAI/Codex/bin"));
    }
    for dir in dirs {
        let file = dir.join(cli);
        if executable(&file) {
            return Some(file);
        }
        #[cfg(windows)]
        if file.extension().is_none() {
            for ext in ["exe", "cmd"] {
                let candidate = file.with_extension(ext);
                if executable(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

pub fn login_command(cli: &str, claude: bool, home: &Path) -> Command {
    let mut cmd = Command::new(cli);
    cmd.current_dir(home);
    if claude {
        cmd.arg("auth");
    }
    cmd.arg("login");
    cmd
}

// None means an interactive login is required. Never capture the CLI's
// account details or run a sample task to test the subscription.
pub fn check(home: &Path, mut p: Provider) -> Result<Option<Provider>> {
    let args = if p.claude {
        ["auth", "status"]
    } else {
        ["login", "status"]
    };
    let mut child = Command::new(&p.cli)
        .args(args)
        .current_dir(home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Cannot run the selected CLI. Check its path")?;
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if start.elapsed() > Duration::from_secs(12) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("Login check timed out. Retry or check the executable.")
        }
        thread::sleep(Duration::from_millis(40));
    };
    if status.code() == Some(1) {
        return Ok(None);
    }
    ensure!(
        status.success(),
        "Login check failed. Check the CLI version or path."
    );
    p = engine::catalog(home, &p)?;
    if p.preferred_model.is_empty() || p.tools.get(&p.preferred_model) == Some(&false) {
        p.preferred_model = p
            .models
            .iter()
            .find(|m| p.tools.get(*m) != Some(&false))
            .context("No model with tool support was found")?
            .clone();
    }
    Ok(Some(p))
}

pub fn apply(cfg: &Settings, index: usize, provider: &Provider) -> Settings {
    let mut updated = cfg.clone();
    updated.providers[index] = provider.clone();
    if !cfg.setup_complete {
        for (i, p) in updated.providers.iter_mut().enumerate() {
            p.auto = i == index;
        }
        updated.routes.fill(Model {
            provider: index,
            ..Model::default()
        });
        updated.setup_complete = true;
    }
    updated
}
