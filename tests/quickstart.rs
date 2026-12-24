//! Offline version of the first task in GETTING_STARTED.md.
//! A fixture stands in for the CLI. The checkout, worktree, review and disk state are real.
#![cfg(feature = "fixtures")]

use anyhow::{Result, ensure};
use cdesk::{
    app::{App, Screen},
    data::{State, Workspace},
    vcs,
};
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};
use std::{
    env, fs,
    process::Command,
    thread,
    time::{Duration, Instant},
};

fn wait(a: &mut App) -> Result<()> {
    let start = Instant::now();
    while a.background != 0 || !a.live.is_empty() {
        a.drain();
        if !a.questions.is_empty() {
            break;
        }
        ensure!(
            start.elapsed() < Duration::from_secs(15),
            "Timeout on {:?}: {}",
            a.screen,
            a.message
        );
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}

#[test]
fn first_task_to_saved_review() -> Result<()> {
    // Isolate both providers from the developer's settings and login.
    let Some(provider) = env::var_os("CDESK_QUICKSTART_FIXTURE") else {
        for name in ["codex", "claude"] {
            let tmp = tempfile::tempdir()?;
            let root = tmp.path().join("cdesk playground");
            fs::create_dir(&root)?;
            let status = Command::new(env::current_exe()?)
                .args(["--exact", "first_task_to_saved_review", "--nocapture"])
                .env("CDESK_QUICKSTART_FIXTURE", name)
                .env("CDESK_HOME", tmp.path().join("state"))
                .env("GIT_CONFIG_GLOBAL", tmp.path().join("empty.gitconfig"))
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .current_dir(root)
                .status()?;
            ensure!(status.success(), "{name} walkthrough failed");
        }
        return Ok(());
    };
    let root = env::current_dir()?;
    ensure!(
        root.ends_with("cdesk playground")
            && env::var_os("CDESK_HOME").as_deref()
                == Some(root.with_file_name("state").as_os_str())
            && (provider == "codex" || provider == "claude"),
        "Run this test with CDESK_QUICKSTART_FIXTURE unset"
    );
    let repo = root.join("hello");
    fs::create_dir(&repo)?;
    vcs::git(&repo, &["init"])?;
    vcs::git(
        &repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-m",
            "Initial commit",
        ],
    )?;
    let open = || App::new(Workspace::open(None)?);
    let key = |a: &mut App, k| a.key(KeyEvent::new(k, M::NONE));
    let mut a = open()?;
    assert_eq!(a.screen, Screen::Setup);
    key(&mut a, if provider == "codex" { K::Home } else { K::End })?;
    key(&mut a, K::Char('e'))?;
    a.key(KeyEvent::new(K::Char('a'), M::CONTROL))?;
    a.insert(env!("CARGO_BIN_EXE_cdesk-fixture"));
    key(&mut a, K::Enter)?;
    key(&mut a, K::Enter)?;
    wait(&mut a)?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.screen, Screen::Home);
    assert!(a.b.projects.is_empty());
    assert!(a.cfg.setup_complete);
    key(&mut a, K::Char('n'))?;
    a.insert("In hello, create README.md containing Hello from cdesk. Do not commit or push.");
    a.key(KeyEvent::new(K::Enter, M::ALT))?;
    wait(&mut a)?;
    assert_eq!(a.questions.len(), 1);
    key(&mut a, K::Char('y'))?;
    wait(&mut a)?;
    assert_eq!(a.b.agent().unwrap().status, State::Done);
    let uid = a.b.task().unwrap().uid.clone();
    let task_dir = a.ws.task_dir(&uid);
    // Simulate the two repository tool calls and edit that a real model would choose.
    let catalog = vcs::discover(&root, &a.ws.home);
    vcs::attach(&task_dir, &catalog, &["hello".into()])?;
    let checkout = &vcs::manifest(&task_dir)?[0].path;
    fs::write(checkout.join("README.md"), "Hello from cdesk\n")?;
    key(&mut a, K::Char('r'))?;
    wait(&mut a)?;
    assert_eq!(a.screen, Screen::Review, "{}", a.message);
    let review = a.rev.as_ref().unwrap();
    assert_eq!(review.doc.new.text, "Hello from cdesk\n");
    assert!(!repo.join("README.md").exists());
    assert!(vcs::git(&repo, &["status", "--porcelain"])?.is_empty());
    a.save()?;
    drop(a);
    let mut reopened = open()?;
    assert_eq!(reopened.screen, Screen::Home);
    assert_eq!(reopened.b.task().unwrap().uid, uid);
    reopened.key(KeyEvent::new(K::Char('r'), M::ALT))?;
    wait(&mut reopened)?;
    assert_eq!(
        reopened.rev.as_ref().unwrap().doc.new.text,
        "Hello from cdesk\n"
    );
    Ok(())
}
