use crate::data::*;
use anyhow::{Context, Result, bail, ensure};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, BufRead, Write},
    path::{Component, Path, PathBuf},
    process::Command,
};

pub fn command(cwd: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(cwd)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(["-c", "core.quotepath=false"]);
    // Backup refs and lock files can exceed MAX_PATH even in short projects.
    // Scope this to cdesk's Git process, leaving the user's settings alone.
    #[cfg(windows)]
    cmd.args(["-c", "core.longpaths=true"]);
    for k in [
        "GIT_DIR",
        "GIT_INDEX_FILE",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
    ] {
        cmd.env_remove(k);
    }
    cmd
}
pub fn bytes(cwd: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let out = command(cwd).args(args).output().context("Starting Git")?;
    ensure!(
        out.status.success(),
        "Git {} failed in {}. {}",
        args[0],
        cwd.display(),
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(out.stdout)
}
pub fn git(cwd: &Path, args: &[&str]) -> Result<String> {
    Ok(String::from_utf8_lossy(&bytes(cwd, args)?)
        .trim()
        .to_owned())
}
pub fn linked(p: &Path) -> bool {
    let Ok(m) = p.symlink_metadata() else {
        return true;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    m.is_symlink()
}
pub fn safe_child(base: &Path, rel: &str) -> Result<PathBuf> {
    let mut dst = base.to_owned();
    for c in Path::new(rel).components() {
        let Component::Normal(name) = c else {
            bail!("Invalid path")
        };
        dst.push(name);
        ensure!(!linked(&dst), "Missing or linked path {rel}");
    }
    ensure!(dst != base, "Empty path");
    Ok(dst)
}
#[derive(Clone, Serialize, Deserialize, Default, Debug, PartialEq)]
pub struct Repo {
    pub name: String,
    pub path: PathBuf,
    pub base: String,
    pub branch: String,
    pub origin: PathBuf,
}
pub fn manifest(dir: &Path) -> Result<Vec<Repo>> {
    let path = dir.join("repos.json");
    if !path.try_exists()? {
        return Ok(vec![]);
    }
    let repos: Vec<Repo> = read(&path)?;
    for r in &repos {
        ensure!(
            Path::new(&r.name)
                .file_name()
                .is_some_and(|n| n == r.name.as_str())
                && r.path == dir.join("work").join(&r.name),
            "Invalid checkout"
        );
    }
    Ok(repos)
}
pub fn verify(r: &Repo) -> Result<()> {
    ensure!(
        !linked(&r.path) && !linked(r.path.parent().context("Invalid worktree")?),
        "Worktree is missing or moved"
    );
    ensure!(
        fs::canonicalize(git(&r.path, &["rev-parse", "--show-toplevel"])?)?
            == fs::canonicalize(&r.path)?,
        "Not the Git root"
    );
    ensure!(
        git(&r.path, &["branch", "--show-current"])? == r.branch,
        "{} changed branch",
        r.name
    );
    ensure!(
        [40, 64].contains(&r.base.len()) && r.base.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid base"
    );
    Ok(())
}
pub type Catalog = BTreeMap<String, PathBuf>;
pub fn discover(root: &Path, home: &Path) -> Catalog {
    fn scan(p: &Path, depth: u8, limit: &mut usize, home: &Path, found: &mut Catalog) {
        if *limit == 0 || linked(p) || p.starts_with(home) {
            return;
        }
        *limit -= 1;
        let dot = p.join(".git");
        if dot.exists() {
            if dot.is_dir()
                && !linked(&dot)
                && let Some(name) = p.file_name().and_then(|n| n.to_str())
            {
                let mut key = name.to_owned();
                if key.eq_ignore_ascii_case("PLAN.md")
                    || key.starts_with('.')
                    || found.keys().any(|k| k.eq_ignore_ascii_case(&key))
                {
                    key = format!(
                        "repo-{}-{}",
                        name,
                        &format!("{:x}", Sha256::digest(p.to_string_lossy().as_bytes()))[..8]
                    );
                }
                if !key.chars().any(char::is_control) {
                    found.insert(key, p.to_owned());
                }
            }
            return;
        }
        if depth == 0 {
            return;
        }
        if let Ok(ls) = fs::read_dir(p) {
            let mut folders = ls
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .collect::<Vec<_>>();
            folders.sort();
            for path in folders {
                let name = path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .to_ascii_lowercase();
                if !name.starts_with('.')
                    && !matches!(
                        name.as_str(),
                        "target"
                            | "venv"
                            | "node_modules"
                            | "dist"
                            | "vendor"
                            | "build"
                            | "out"
                            | "__pycache__"
                            | "site-packages"
                    )
                {
                    scan(&path, depth - 1, limit, home, found)
                }
            }
        }
    }
    let mut out = Catalog::new();
    let mut limit = 12000;
    if let Ok(path) = root.canonicalize() {
        let private = home.canonicalize().unwrap_or_else(|_| home.to_owned());
        scan(&path, 4, &mut limit, &private, &mut out)
    }
    out
}
pub(crate) fn guard(dir: &Path) -> Result<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("repos.lock"))?;
    file.lock_exclusive()?;
    Ok(file)
}
pub fn attach(dir: &Path, catalog: &Catalog, keys: &[String]) -> Result<Vec<String>> {
    ensure!(
        !keys.is_empty() && keys.len() <= 50,
        "Select 1–50 repository IDs"
    );
    let uid = dir.file_name().unwrap_or_default().to_string_lossy();
    ensure!(
        uid.len() == 16 && uid.bytes().all(|c| c.is_ascii_hexdigit()),
        "Invalid task ID"
    );
    let _guard = guard(dir)?;
    let mut repos = manifest(dir)?;
    let mut names = vec![];
    let work = dir.join("work");
    private(&work)?;
    for key in keys {
        let origin = catalog.get(key).context("Unknown repository ID")?;
        ensure!(
            Path::new(key)
                .file_name()
                .is_some_and(|n| n == key.as_str())
                && !key.starts_with('.'),
            "Invalid name"
        );
        ensure!(
            !linked(origin) && origin.join(".git").is_dir() && !linked(&origin.join(".git")),
            "Missing main checkout"
        );
        if let Some(r) = repos.iter().find(|r| &r.origin == origin) {
            verify(r)?;
            names.push(r.name.clone());
            continue;
        }
        let base = git(origin, &["rev-parse", "--verify", "HEAD^{commit}"])?;
        let branch = format!("cdesk/task-{}", &uid[..12]);
        let path = work.join(key);
        ensure!(
            !path.try_exists()? && !path.is_symlink(),
            "Worktree path already occupied"
        );
        let hooks = format!("core.hooksPath={}", dir.join("no-hooks").display());
        git(
            origin,
            &[
                "-c",
                &hooks,
                "worktree",
                "add",
                "-b",
                &branch,
                &path.to_string_lossy(),
                &base,
            ],
        )?;
        repos.push(Repo {
            name: key.clone(),
            path,
            branch,
            origin: origin.clone(),
            base,
        });
        save(&dir.join("repos.json"), &repos)?;
        names.push(key.clone());
    }
    Ok(names)
}
pub fn history(dir: &Path) -> Result<String> {
    let mut text = String::new();
    for r in manifest(dir)? {
        verify(&r)?;
        text += &format!(
            "{}\n{}    {}\n{}\n{}\n\n",
            r.name,
            r.branch,
            &r.base[..10],
            git(&r.path, &["status", "--short"])?,
            git(
                &r.path,
                &[
                    "log",
                    "-60",
                    "--oneline",
                    "--graph",
                    "--decorate",
                    &format!("{}..HEAD", r.base)
                ]
            )?
        );
    }
    if text.is_empty() {
        text = "No repositories attached yet.".into()
    }
    Ok(text)
}
pub fn remove_clean(dir: &Path) -> Result<usize> {
    let _guard = guard(dir)?;
    let items = manifest(dir)?;
    for r in &items {
        if r.path.try_exists()? {
            verify(r)?;
            ensure!(
                git(
                    &r.path,
                    &[
                        "status",
                        "--porcelain",
                        "--ignored",
                        "--untracked-files=all"
                    ]
                )?
                .is_empty(),
                "{} has local or ignored files. Nothing removed.",
                r.name
            )
        }
    }
    let mut removed = 0;
    for r in &items {
        if r.path.try_exists()? {
            verify(r)?;
            git(
                &r.origin,
                &["worktree", "remove", &r.path.to_string_lossy()],
            )?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Recover from the manifest, including tasks cleaned by earlier releases.
/// Retry only the missing checkouts if a previous reopen was interrupted.
pub fn restore_missing(dir: &Path) -> Result<usize> {
    if !dir.try_exists()? {
        return Ok(0);
    }
    ensure!(!linked(dir), "Task directory moved");
    let _guard = guard(dir)?;
    let items = manifest(dir)?;
    if items.is_empty() {
        return Ok(0);
    }
    let work = dir.join("work");
    private(&work)?;
    ensure!(!linked(&work), "Task worktree directory moved");
    let mut missing = vec![];
    for r in &items {
        if r.path.try_exists()? {
            verify(r).with_context(|| format!("Check the existing worktree for {}", r.name))?;
            continue;
        }
        ensure!(
            !r.path.is_symlink(),
            "{} has a linked worktree path",
            r.name
        );
        ensure!(
            !linked(&r.origin) && r.origin.join(".git").is_dir() && !linked(&r.origin.join(".git")),
            "Cannot find the original repository for {}",
            r.name
        );
        // Check all saved branches before creating any worktrees. Do not let
        // Git guess a remote or fall back to a tag if a local branch is gone.
        git(
            &r.origin,
            &[
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/heads/{}", r.branch),
            ],
        )
        .with_context(|| format!("Cannot find {} in {}", r.branch, r.name))?;
        missing.push(r);
    }
    let hooks = format!("core.hooksPath={}", dir.join("no-hooks").display());
    for r in &missing {
        git(
            &r.origin,
            &[
                "-c",
                &hooks,
                "worktree",
                "add",
                "--",
                &r.path.to_string_lossy(),
                &r.branch,
            ],
        )
        .with_context(|| format!("Cannot restore {}", r.name))?;
        verify(r)?;
    }
    Ok(missing.len())
}
#[derive(Clone, Debug, PartialEq)]
pub struct Push {
    pub repo: Repo,
    pub head: String,
    pub remote: String,
}
impl Push {
    pub fn prepare(dir: &Path, name: &str) -> Result<Self> {
        let repo = manifest(dir)?
            .into_iter()
            .find(|r| r.name == name)
            .context("Unknown task repository")?;
        verify(&repo)?;
        let p = &repo.path;
        ensure!(
            git(p, &["status", "--porcelain"])?.is_empty(),
            "Commit the intended changes before pushing"
        );
        let head = git(p, &["rev-parse", "HEAD"])?;
        ensure!(head != repo.base, "No new commits");
        let remote = Self::destination(p)?;
        Ok(Self { repo, head, remote })
    }
    pub(crate) fn destination(p: &Path) -> Result<String> {
        let remote = git(p, &["remote", "get-url", "--push", "--all", "origin"])?;
        ensure!(
            !remote.contains(['\r', '\n', '?', '#'])
                && !remote.contains("::")
                && ((remote.starts_with("https://") && !remote.contains('@'))
                    || remote.starts_with("git@")
                    || (remote.starts_with("ssh://")
                        && !remote[6..].split('/').next().unwrap_or("").contains(':'))
                    || Path::new(&remote).is_absolute()),
            "Expected a single origin without credentials"
        );
        ensure!(
            git(p, &["config", "--bool", "remote.origin.mirror"]).unwrap_or_default() != "true",
            "Refusing mirror push"
        );
        Ok(remote)
    }
    pub fn send(&self, dir: &Path) -> Result<String> {
        ensure!(
            Self::prepare(dir, &self.repo.name)? == *self,
            "Branch, commit or remote changed. Request approval again."
        );
        git(
            &self.repo.path,
            &[
                "-c",
                "push.followTags=false",
                "push",
                "--no-recurse-submodules",
                "--",
                &self.remote,
                &format!("{}:refs/heads/{}", self.head, self.repo.branch),
            ],
        )?;
        Ok(format!(
            "Pushed {} at {}",
            self.repo.branch,
            &self.head[..10]
        ))
    }
}
fn dispatch(dir: &Path, catalog: &Catalog, method: &str, p: &Value) -> Result<Value> {
    match method {
        "initialize" => Ok(
            json!({"protocolVersion":p["protocolVersion"].as_str().unwrap_or("2025-06-18"),"capabilities":{"tools":{}},"serverInfo":{"name":"cdesk_repos","version":env!("CARGO_PKG_VERSION")}}),
        ),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools":[
 {"name":"list_repositories","description":"List the available repository IDs and their read-only original paths.","inputSchema":{"type":"object","properties":{}}},
 {"name":"use_repositories","description":"Attach shared worktrees of the requested IDs to this task before editing.","inputSchema":{"type":"object","properties":{"ids":{"type":"array","items":{"type":"string"}}},"required":["ids"]}}]})),
        "tools/call" => {
            let value = match p["name"].as_str() {
                Some("list_repositories") => json!(catalog),
                Some("use_repositories") => json!(attach(
                    dir,
                    catalog,
                    &serde_json::from_value::<Vec<String>>(p["arguments"]["ids"].clone())?
                )?),
                _ => bail!("Unknown repository tool"),
            };
            Ok(json!({"content":[{"type":"text","text":value.to_string()}]}))
        }
        _ => bail!("Unknown method"),
    }
}
pub fn serve(path: &Path) -> Result<()> {
    let dir = path.parent().context("Missing task directory")?;
    let catalog: Catalog = read(path)?;
    for line in io::stdin().lock().lines() {
        let v: Value = serde_json::from_str(&line?)?;
        let Some(id) = v.get("id") else { continue };
        let mut reply = json!({"jsonrpc":"2.0","id":id});
        match dispatch(
            dir,
            &catalog,
            v["method"].as_str().unwrap_or(""),
            &v["params"],
        ) {
            Ok(result) => reply["result"] = result,
            Err(e) => reply["error"] = json!({"code":-32602,"message":e.to_string()}),
        }
        println!("{reply}");
        io::stdout().flush()?;
    }
    Ok(())
}
