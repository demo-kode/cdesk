use super::{Action, Job, Message};
use crate::{
    capture, review,
    vcs::{self, Push, Repo, git},
};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::HashSet,
    path::Path,
    process::{Command, Stdio},
};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Target {
    pub repo: Repo,
    pub head: String,
    pub remote: String,
    pub count: usize,
    tree: String,
    index: String,
    pub github: Option<String>,
}

fn github(remote: &str) -> Result<String> {
    let slug = [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ]
    .iter()
    .find_map(|prefix| remote.strip_prefix(prefix))
    .context("PR creation needs a GitHub origin. You can still commit or push.")?;
    let slug = slug.trim_end_matches('/');
    let slug = slug.strip_suffix(".git").unwrap_or(slug);
    let (owner, repo) = slug.split_once('/').context("Expected owner/repository")?;
    ensure!(
        [owner, repo].iter().all(|s| !s.is_empty()
            && !s.starts_with(['-', '.'])
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))),
        "Invalid GitHub repository"
    );
    Ok(slug.to_owned())
}

// Compare the full snapshot, including hidden tests, binary files, renames
// and untracked files. Never silently substitute a newer working copy.
fn verify_snapshot(job: &Job, repos: &[Repo]) -> Result<()> {
    let conn = review::db(&job.db)?;
    let sid: i64 = conn.query_row(
        "SELECT id FROM revs WHERE task=? ORDER BY id DESC LIMIT 1",
        [&job.uid],
        |r| r.get(0),
    )?;
    ensure!(sid == job.sid, "Review changed. Reopen PrePR.");
    let mut q = conn.prepare("SELECT hash FROM files WHERE sid=? ORDER BY idx")?;
    let expected = q
        .query_map([sid], |r| r.get::<_, Vec<u8>>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let files = capture::capture(repos)?;
    ensure!(
        files.iter().map(capture::Change::key).eq(expected),
        "Changes since review. Refresh PrePR and check the new diff."
    );
    Ok(())
}

// Build a candidate tree in a disposable index. The checkout, branch and
// existing staged changes are untouched while the user checks the proposal.
fn tree(repo: &Repo, index: &str) -> Result<String> {
    let scratch = tempfile::tempdir()?;
    let staged = |args: &[&str]| -> Result<String> {
        let out = vcs::command(&repo.path)
            .env("GIT_INDEX_FILE", scratch.path().join("index"))
            .args(args)
            .output()?;
        ensure!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
        Ok(String::from_utf8(out.stdout)?.trim().to_owned())
    };
    staged(&["read-tree", index])?;
    staged(&["add", "--all", "--", "."])?;
    staged(&["write-tree"])
}

fn target(repo: &Repo, action: Action) -> Result<Target> {
    vcs::verify(repo)?;
    let dir = &repo.path;
    let head = git(dir, &["rev-parse", "HEAD"])?;
    git(dir, &["merge-base", "--is-ancestor", &repo.base, &head])
        .context("Task branch no longer descends from its base")?;
    let git_dir = git(dir, &["rev-parse", "--absolute-git-dir"])?;
    ensure!(
        ![
            "MERGE_HEAD",
            "REVERT_HEAD",
            "CHERRY_PICK_HEAD",
            "rebase-merge",
            "rebase-apply",
            "sequencer"
        ]
        .iter()
        .any(|f| Path::new(&git_dir).join(f).exists()),
        "Finish the current Git operation first"
    );
    let index = git(dir, &["write-tree"]).context("Resolve conflicts before submitting")?;
    let tree = tree(repo, &index)?;
    let old = git(dir, &["rev-parse", "HEAD^{tree}"])?;
    if index != old && index != tree {
        // Include separately staged and unstaged files together. A third,
        // staged-only version of the same file would be lost on submit.
        let paths = |from: &str, to: &str| -> Result<HashSet<String>> {
            let names = vcs::bytes(
                dir,
                &[
                    "diff-tree",
                    "-r",
                    "--no-commit-id",
                    "--name-only",
                    "--no-renames",
                    "-z",
                    from,
                    to,
                ],
            )?;
            Ok(std::str::from_utf8(&names)?
                .split_terminator('\0')
                .map(str::to_owned)
                .collect())
        };
        ensure!(
            paths(&old, &index)?.is_disjoint(&paths(&index, &tree)?),
            "A file has both staged and unstaged edits. Finish staging or unstage that file first."
        );
    }
    ensure!(
        tree != git(dir, &["rev-parse", &format!("{}^{{tree}}", repo.base)])?,
        "Nothing to commit against the task base"
    );
    let count = git(
        dir,
        // End revisions explicitly. Git otherwise probes the 82-character
        // range as a filename, which fails in deep Windows worktrees.
        &[
            "rev-list",
            "--count",
            &format!("{}..{head}", repo.base),
            "--",
        ],
    )?
    .parse()?;
    let remote = if action.push() {
        Push::destination(dir).context("Check the origin push URL")?
    } else {
        String::new()
    };
    let github = action.pr().then(|| github(&remote)).transpose()?;
    Ok(Target {
        repo: repo.clone(),
        head,
        tree,
        index,
        count,
        remote,
        github,
    })
}

fn inspect(job: &Job) -> Result<Vec<Target>> {
    let repos = vcs::manifest(&job.dir)?;
    ensure!(!job.messages.is_empty(), "Select a repository");
    let mut targets = Vec::new();
    for msg in &job.messages {
        let repo = repos
            .iter()
            .find(|r| r.name == msg.repo)
            .context("Task checkout missing")?;
        ensure!(
            repo.branch == format!("cdesk/task-{}", &job.uid[..12]),
            "Expected the task branch"
        );
        targets.push(target(repo, job.action).with_context(|| repo.name.clone())?);
    }
    verify_snapshot(job, &repos)?;
    Ok(targets)
}

pub(super) fn prepare(job: &Job) -> Result<Vec<Target>> {
    #[cfg(any(test, feature = "fixtures"))]
    if job.fixture {
        return Ok(job
            .messages
            .iter()
            .map(|m| Target {
                repo: Repo {
                    name: m.repo.clone(),
                    branch: "cdesk/task-fixture".into(),
                    ..Default::default()
                },
                head: "fixture".into(),
                count: 2,
                tree: String::new(),
                index: String::new(),
                remote: if job.action.push() {
                    format!("https://github.com/example/{}", m.repo)
                } else {
                    String::new()
                },
                github: job.action.pr().then(|| format!("example/{}", m.repo)),
            })
            .collect());
    }
    let _guard = vcs::guard(&job.dir)?;
    inspect(job)
}

fn gh(slug: &str, args: &[&str]) -> Result<String> {
    let out = Command::new("gh")
        .args(args)
        .args(["--repo", slug])
        .env("GH_HOST", "github.com")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .stdin(Stdio::null())
        .output()
        .context("Install GitHub CLI (gh) and sign in for pull requests")?;
    ensure!(
        out.status.success(),
        "GitHub CLI failed. {}",
        String::from_utf8_lossy(&out.stderr).trim()
    );
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}

fn pr_args<'a>(target: &'a Target, msg: &'a Message, draft: bool) -> Vec<&'a str> {
    let mut args = vec![
        "pr",
        "create",
        "--head",
        &target.repo.branch,
        "--title",
        &msg.title,
        "--body",
        &msg.body,
    ];
    if draft {
        args.push("--draft");
    }
    args
}

fn reusable(t: &Target, m: &Message) -> Result<bool> {
    let text = git(
        &t.repo.path,
        &["show", "-s", "--format=%P%n%T%n%B", &t.head],
    )?;
    Ok(text == format!("{}\n{}\n{}\n\n{}", t.repo.base, t.tree, m.title, m.body))
}

fn check_remote(t: &Target, reuse: bool) -> Result<()> {
    let branch = format!("refs/heads/{}", t.repo.branch);
    let result = git(
        &t.repo.path,
        &["ls-remote", "--heads", "--", &t.remote, &branch],
    )?;
    if let Some(sha) = result.split_whitespace().next() {
        ensure!(
            (reuse && sha == t.head)
                || git(
                    &t.repo.path,
                    &["merge-base", "--is-ancestor", sha, &t.repo.base]
                )
                .is_ok(),
            "Remote branch already has different commits. A squash would require a force push."
        );
    }
    if let Some(slug) = &t.github {
        let open = gh(
            slug,
            &[
                "pr",
                "list",
                "--state",
                "open",
                "--head",
                &t.repo.branch,
                "--json",
                "url",
                "--jq",
                ".[].url",
            ],
        )?;
        ensure!(open.is_empty(), "Pull request already open. {open}");
    }
    Ok(())
}

fn commit(t: &Target, m: &Message) -> Result<String> {
    let dir = &t.repo.path;
    vcs::verify(&t.repo)?;
    ensure!(
        git(dir, &["rev-parse", "HEAD"])? == t.head
            && git(dir, &["write-tree"])? == t.index
            && tree(&t.repo, &t.index)? == t.tree,
        "Changes since approval. Refresh PrePR."
    );
    if reusable(t, m)? {
        return Ok(t.head.clone());
    }
    let new = git(
        dir,
        &[
            "commit-tree",
            &t.tree,
            "-p",
            &t.repo.base,
            "-m",
            &m.title,
            "-m",
            &m.body,
        ],
    )?;
    let backup = format!("refs/cdesk/before-submit/{}/{}", t.repo.branch, t.head);
    git(dir, &["update-ref", &backup, &t.head])?;
    let branch = format!("refs/heads/{}", t.repo.branch);
    git(
        dir,
        &[
            "update-ref",
            "-m",
            "cdesk PrePR submit",
            &branch,
            &new,
            &t.head,
        ],
    )?;
    // Synchronize the index only. Never check out or delete working files.
    git(dir, &["read-tree", &new])
        .with_context(|| format!("Created {new}, could not synchronize index"))?;
    Ok(new)
}

pub(super) fn execute(job: &Job, approved: &[Target]) -> Result<Vec<String>> {
    #[cfg(any(test, feature = "fixtures"))]
    if job.fixture {
        return Ok(job
            .messages
            .iter()
            .map(|m| format!("{}   {} (simulated)", m.repo, job.action.label()))
            .collect());
    }
    let _guard = vcs::guard(&job.dir)?;
    ensure!(
        inspect(job)? == approved,
        "Branch, files or destination changed. Check the submission again."
    );
    // Fail early on an unavailable remote, non-fast-forward push or existing PR.
    for (t, m) in approved.iter().zip(&job.messages) {
        if job.action.push() {
            check_remote(t, reusable(t, m)?).with_context(|| t.repo.name.clone())?;
        }
    }
    let mut log = Vec::new();
    for (t, m) in approved.iter().zip(&job.messages) {
        let mut run = || -> Result<()> {
            let sha = commit(t, m)?;
            log.push(format!("{}   Committed {}", m.repo, &sha[..10]));
            if job.action.push() {
                let push = Push {
                    repo: t.repo.clone(),
                    head: sha,
                    remote: t.remote.clone(),
                };
                push.send(&job.dir)?;
                log.push(format!("{}   Pushed {}", m.repo, t.repo.branch));
            }
            if let Some(slug) = &t.github {
                let url = gh(slug, &pr_args(t, m, job.action == Action::Draft))?;
                log.push(url);
            }
            Ok(())
        };
        if let Err(err) = run() {
            bail!(
                "{}Stopped at {}. {err:#}",
                log.iter().map(|s| format!("{s}\n")).collect::<String>(),
                m.repo
            );
        }
    }
    Ok(log)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_destinations_and_pr_text_are_explicit() -> Result<()> {
        for url in [
            "git@github.com:dev/repo.git",
            "ssh://git@github.com/dev/repo",
            "https://github.com/dev/repo/",
        ] {
            assert_eq!(github(url)?, "dev/repo");
        }
        for url in [
            "https://example.org/dev/repo",
            "git@github.com:owner/repo/other",
            "https://github.com/--help/repo",
        ] {
            assert!(github(url).is_err());
        }
        let msg = Message {
            repo: "repo".into(),
            title: "[#1234] Task - fix 'quoted' text".into(),
            body: "- Add a check\n- Test $PATH".into(),
        };
        let job = Job {
            dir: Default::default(),
            db: Default::default(),
            uid: "fixture".into(),
            sid: 0,
            action: Action::Pr,
            fixture: true,
            messages: vec![msg.clone()],
        };
        let targets = prepare(&job)?;
        let expected = [
            "pr",
            "create",
            "--head",
            "cdesk/task-fixture",
            "--title",
            &msg.title,
            "--body",
            &msg.body,
        ];
        assert_eq!(pr_args(&targets[0], &msg, false), expected);
        let mut draft = expected.to_vec();
        draft.push("--draft");
        assert_eq!(pr_args(&targets[0], &msg, true), draft);
        Ok(())
    }
}
