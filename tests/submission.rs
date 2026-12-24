use anyhow::Result;
use cdesk::{
    app::{App, Screen},
    data::*,
    submission::Stage,
    ui,
    vcs::{self, Repo, git},
};
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};
use ratatui::{Terminal, backend::TestBackend};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn key(a: &mut App, k: K) -> Result<()> {
    a.key(KeyEvent::new(k, M::NONE))
}
fn press(a: &mut App, k: char) -> Result<()> {
    key(a, K::Char(k))
}
fn send(a: &mut App) -> Result<()> {
    a.key(KeyEvent::new(K::Enter, M::ALT))
}
fn wait(a: &mut App) {
    let start = Instant::now();
    while a.background > 0 || a.shipping.as_ref().is_some_and(|s| s.busy()) {
        a.drain();
        assert!(start.elapsed().as_secs() < 30, "Timeout: {}", a.message);
        thread::sleep(Duration::from_millis(15));
    }
}
fn check(a: &App, stage: Stage) {
    let s = a.shipping.as_ref().unwrap();
    assert_eq!(s.stage, stage, "{} {}", s.status(), s.report());
}
fn view(a: &App, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|f| ui::draw(f, a)).unwrap();
    term.backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect()
}
fn review(a: &mut App) -> Result<()> {
    press(a, 'r')?;
    wait(a);
    assert_eq!(a.screen, Screen::Review, "{}", a.message);
    assert!(view(a, 110, 28).contains("Ctrl+S  Submit"));
    a.key(KeyEvent::new(K::Char('s'), M::CONTROL))?;
    check(a, Stage::Choose);
    Ok(())
}
fn edit(a: &mut App, value: &str) -> Result<()> {
    a.key(KeyEvent::new(K::Char('a'), M::CONTROL))?;
    a.insert(value);
    Ok(())
}

#[test]
fn ctrl_s_opens_submit_from_files_and_code_without_sending_drafts() -> Result<()> {
    let mut a = App::new(Workspace::fixture()?)?;
    let shortcut = KeyEvent::new(K::Char('s'), M::CONTROL);
    a.key(shortcut)?;
    assert!(a.shipping.is_none());
    press(&mut a, 'r')?;
    wait(&mut a);
    assert_eq!(a.screen, Screen::Review);
    let footer = view(&a, 52, 14);
    assert!(footer.contains("Ctrl+S  Submit") && !footer.contains("Shift+S"));
    assert_eq!(
        a.help_items()
            .iter()
            .filter(|(k, _)| *k == "Ctrl+S")
            .count(),
        1
    );
    a.key(KeyEvent::new(K::Char('S'), M::SHIFT))?;
    assert!(a.shipping.is_none());
    a.key(shortcut)?;
    check(&a, Stage::Choose);
    key(&mut a, K::Esc)?;
    key(&mut a, K::Right)?;
    assert!(!a.rev.as_ref().unwrap().files_focus);
    press(&mut a, 'S')?;
    assert!(a.shipping.is_none());
    a.key(shortcut)?;
    check(&a, Stage::Choose);
    press(&mut a, 'a')?;
    edit(&mut a, "My title\n\n- My change")?;
    a.key(shortcut)?;
    check(&a, Stage::Edit);
    assert_eq!(a.focused_input().unwrap().text, "My title\n\n- My change");
    Ok(())
}

#[test]
fn older_submit_defaults_migrate_without_clobbering_custom_bindings() -> Result<()> {
    let ws = Workspace::fixture()?;
    let mut old = serde_json::to_value(Settings::default())?;
    old.as_object_mut().unwrap().remove("review_keys_version");
    old["review_keys"]["Submit"] = "S".into();
    save(&ws.settings_path(), &old)?;
    let migrated = ws.settings()?;
    assert_eq!(migrated.review_keys["Submit"], "Ctrl+S");
    old["review_keys"]["Submit"] = "z".into();
    save(&ws.settings_path(), &old)?;
    let mut a = App::new(ws)?;
    assert_eq!(a.cfg.review_keys["Submit"], "z");
    press(&mut a, 'r')?;
    wait(&mut a);
    a.key(KeyEvent::new(K::Char('s'), M::CONTROL))?;
    assert!(a.shipping.is_none());
    assert!(view(&a, 110, 28).contains("z  Submit"));
    press(&mut a, 'z')?;
    check(&a, Stage::Choose);
    Ok(())
}

#[test]
fn every_fixture_action_is_editable_and_requires_confirmation() -> Result<()> {
    for action in ['a', 'B', 'c', 'D'] {
        let mut a = App::new(Workspace::fixture()?)?;
        review(&mut a)?;
        for size in [(52, 14), (115, 34)] {
            let text = view(&a, size.0, size.1);
            for label in [
                "[A] Commit locally",
                "[B] Commit and push",
                "[C] Commit, push and open PR",
                "[D] Commit, push and open draft PR",
            ] {
                assert!(text.contains(label), "{label} {text}");
            }
        }
        press(&mut a, ' ')?;
        press(&mut a, action)?;
        check(&a, Stage::Edit);
        let original = a.focused_input().unwrap().text.clone();
        assert!(original.starts_with("Prevent duplicate charges - ") && original.contains("\n- "));
        edit(&mut a, "New title\n\n- Change only this repository")?;
        key(&mut a, K::Tab)?;
        assert_ne!(
            a.focused_input().unwrap().text,
            "New title\n\n- Change only this repository"
        );
        key(&mut a, K::BackTab)?;
        send(&mut a)?;
        wait(&mut a);
        check(&a, Stage::Confirm);
        let detail = a.shipping.as_ref().unwrap().report();
        assert!(detail.contains("New title\n- Change only this repository"));
        assert!(!detail.contains("checkout-web"));
        assert_eq!(detail.contains("Push to "), action != 'a');
        assert_eq!(detail.contains("PR target"), matches!(action, 'c' | 'D'));
        press(&mut a, 'n')?;
        check(&a, Stage::Edit);
        send(&mut a)?;
        wait(&mut a);
        press(&mut a, 'Y')?;
        wait(&mut a);
        check(&a, Stage::Result);
        assert!(a.shipping.as_ref().unwrap().report().contains("simulated"));
        key(&mut a, K::Esc)?;
        assert!(a.shipping.is_none() && a.screen == Screen::Review);
    }
    Ok(())
}

fn setup(names: &[&str]) -> Result<(App, Vec<Repo>)> {
    let mut ws = Workspace::fixture()?;
    ws.fixture = false;
    let mut task = Task::new("[#0072] Restore carts", Model::default());
    task.agents[0].post("agent", "Private conversation");
    let dir = ws.task_dir(&task.uid);
    fs::create_dir_all(&dir)?;
    let mut catalog = vcs::Catalog::default();
    let mut keys = vec![];
    for name in names {
        let origin = ws.home.join(name);
        fs::create_dir(&origin)?;
        git(&origin, &["init", "-b", "main"])?;
        for (k, v) in [
            ("user.name", "Test"),
            ("user.email", "test@example.invalid"),
            ("commit.gpgSign", "false"),
            ("core.autocrlf", "false"),
            ("core.hooksPath", "no-hooks"),
        ] {
            git(&origin, &["config", k, v])?;
        }
        fs::write(origin.join("main.txt"), "old UI\n")?;
        git(&origin, &["add", "."])?;
        git(&origin, &["commit", "-m", "base"])?;
        catalog.insert(name.to_string(), origin);
        keys.push(name.to_string());
    }
    vcs::attach(&dir, &catalog, &keys)?;
    let repos = vcs::manifest(&dir)?;
    for repo in &repos {
        let path = &repo.path;
        for content in ["intermediate", "new UI"] {
            fs::write(path.join("main.txt"), format!("{content}\n"))?;
            git(path, &["commit", "-am", content])?;
        }
        fs::write(path.join("untracked.txt"), "new\n")?;
    }
    save(&ws.settings_path(), &Settings::default())?;
    let mut a = App::new(ws)?;
    a.b.projects.push(Project {
        name: "Test".into(),
        tasks: vec![task],
        ..Default::default()
    });
    Ok((a, repos))
}

#[test]
fn commit_range_is_never_interpreted_as_a_worktree_path() -> Result<()> {
    let (mut a, repos) = setup(&["web"])?;
    let repo = &repos[0];
    let head = git(&repo.path, &["rev-parse", "HEAD"])?;
    // Force the ambiguous lookup even on hosts without a path length limit.
    let range = format!("{}..{head}", repo.base);
    fs::write(repo.path.join(range), "ordinary file")?;
    review(&mut a)?;
    press(&mut a, 'a')?;
    check(&a, Stage::Consent);
    press(&mut a, 'n')?;
    send(&mut a)?;
    wait(&mut a);
    check(&a, Stage::Confirm);
    Ok(())
}

#[test]
fn squash_only_reviewed_task_branches_and_keep_original_commits() -> Result<()> {
    let (mut a, repos) = setup(&["web", "api"])?;
    let old = git(&repos[0].path, &["rev-parse", "HEAD"])?;
    fs::write(repos[0].path.join("staged.txt"), "staged\n")?;
    git(&repos[0].path, &["add", "staged.txt"])?;
    git(&repos[1].path, &["add", "untracked.txt"])?;
    git(&repos[1].path, &["commit", "-m", "agent finished"])?;
    review(&mut a)?;
    press(&mut a, 'a')?;
    check(&a, Stage::Consent);
    press(&mut a, 'n')?;
    edit(
        &mut a,
        "[#0072] Restore carts - load stored items\n\n- Load carts",
    )?;
    key(&mut a, K::Tab)?;
    edit(
        &mut a,
        "[#0072] Restore carts - display saved carts\n\n- Show saved items",
    )?;
    send(&mut a)?;
    wait(&mut a);
    check(&a, Stage::Confirm);
    assert_eq!(git(&repos[0].path, &["rev-parse", "HEAD"])?, old);
    assert!(git(&repos[0].path, &["status", "--porcelain"])?.contains("?? untracked"));
    press(&mut a, 'y')?;
    wait(&mut a);
    check(&a, Stage::Result);
    let log = a.shipping.as_ref().unwrap().report();
    assert!(
        log.contains("web   Committed") && log.contains("api   Committed"),
        "{log}"
    );
    for r in &repos {
        assert_eq!(git(&r.path, &["rev-parse", "HEAD^"])?, r.base);
        assert_eq!(git(&r.origin, &["rev-parse", "HEAD"])?, r.base);
        assert!(git(&r.path, &["status", "--porcelain"])?.is_empty());
        assert_eq!(git(&r.path, &["show", "HEAD:untracked.txt"])?, "new");
    }
    assert_eq!(
        git(&repos[0].path, &["log", "-1", "--format=%B"])?,
        "[#0072] Restore carts - display saved carts\n\n- Show saved items"
    );
    assert_eq!(git(&repos[0].path, &["show", "HEAD:staged.txt"])?, "staged");
    assert_eq!(
        git(
            &repos[0].path,
            &[
                "rev-parse",
                &format!("refs/cdesk/before-submit/{}/{old}", repos[0].branch)
            ]
        )?,
        old
    );
    Ok(())
}

#[test]
fn preserve_staged_only_content_when_the_same_file_has_working_edits() -> Result<()> {
    let (mut a, repos) = setup(&["web"])?;
    let path = &repos[0].path;
    fs::write(path.join("main.txt"), "only in index\n")?;
    git(path, &["add", "main.txt"])?;
    fs::write(path.join("main.txt"), "in workspace\n")?;
    let head = git(path, &["rev-parse", "HEAD"])?;
    review(&mut a)?;
    press(&mut a, 'a')?;
    press(&mut a, 'n')?;
    send(&mut a)?;
    wait(&mut a);
    check(&a, Stage::Edit);
    assert!(
        a.shipping
            .as_ref()
            .unwrap()
            .status()
            .contains("staged and unstaged")
    );
    assert_eq!(git(path, &["rev-parse", "HEAD"])?, head);
    assert_eq!(git(path, &["show", ":main.txt"])?, "only in index");
    assert_eq!(fs::read_to_string(path.join("main.txt"))?, "in workspace\n");
    Ok(())
}

#[test]
fn push_to_local_bare_origin_only_on_reconfirmed_snapshot() -> Result<()> {
    let (mut a, repos) = setup(&["web"])?;
    // Windows sandbox TEMP paths can contain '#' which cdesk forbids in push URLs.
    let local = tempfile::tempdir_in(std::env::current_dir()?)?;
    let remote = local.path().join("bare origin.git");
    git(local.path(), &["init", "--bare", "bare origin.git"])?;
    let r = &repos[0];
    git(
        &r.path,
        &[
            "remote",
            "add",
            "origin",
            &remote
                .to_str()
                .unwrap()
                .trim_start_matches(r"\\?\")
                .replace('\\', "/"),
        ],
    )?;
    review(&mut a)?;
    press(&mut a, 'b')?;
    press(&mut a, 'n')?;
    send(&mut a)?;
    wait(&mut a);
    check(&a, Stage::Confirm);
    let old = git(&r.path, &["rev-parse", "HEAD"])?;
    fs::write(r.path.join("late.txt"), "not reviewed")?;
    press(&mut a, 'y')?;
    wait(&mut a);
    let log = a.shipping.as_ref().unwrap().report();
    assert!(log.contains("Changes since review"), "{log}");
    assert_eq!(git(&r.path, &["rev-parse", "HEAD"])?, old);
    assert!(git(&remote, &["branch"])?.is_empty());
    fs::remove_file(r.path.join("late.txt"))?;
    key(&mut a, K::Enter)?;
    send(&mut a)?;
    wait(&mut a);
    check(&a, Stage::Confirm);
    press(&mut a, 'y')?;
    wait(&mut a);
    let log = a.shipping.as_ref().unwrap().report();
    assert!(log.contains("Pushed"), "{log}");
    assert_eq!(
        git(&remote, &["rev-parse", &r.branch])?,
        git(&r.path, &["rev-parse", "HEAD"])?
    );
    // A retry with the exact same text can reuse the commit, but a changed
    // message would overwrite a remote commit. Neither branch should move.
    let pushed = git(&r.path, &["rev-parse", "HEAD"])?;
    key(&mut a, K::Esc)?;
    a.key(KeyEvent::new(K::Char('s'), M::CONTROL))?;
    press(&mut a, 'b')?;
    press(&mut a, 'n')?;
    edit(&mut a, "Rewrite\n\n- Change title")?;
    send(&mut a)?;
    wait(&mut a);
    check(&a, Stage::Confirm);
    press(&mut a, 'y')?;
    wait(&mut a);
    let log = a.shipping.as_ref().unwrap().report();
    assert!(log.contains("force push"), "{log}");
    assert_eq!(git(&r.path, &["rev-parse", "HEAD"])?, pushed);
    assert_eq!(git(&remote, &["rev-parse", &r.branch])?, pushed);
    Ok(())
}

#[test]
#[cfg(feature = "fixtures")]
fn saved_review_model_drafts_without_task_approval_and_preserves_edits() -> Result<()> {
    for claude in [true, false] {
        let (mut a, _) = setup(&["web"])?;
        let p = &mut a.cfg.providers[1];
        p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
        p.claude = claude;
        p.auto = false;
        p.url.clear();
        a.cfg.routes[3] = Model {
            provider: 1,
            name: if claude { "claude-mock" } else { "mock" }.into(),
            effort: "high".into(),
        };
        save(&a.ws.settings_path(), &a.cfg)?;
        a.cfg = a.ws.settings()?;
        assert!(a.b.task().unwrap().approved.is_empty());
        review(&mut a)?;
        press(&mut a, 'c')?;
        check(&a, Stage::Edit);
        assert!(
            a.focused_input()
                .unwrap()
                .text
                .starts_with("[#0072] Restore carts - ")
        );
        wait(&mut a);
        let status = a.shipping.as_ref().unwrap().status().to_owned();
        assert_eq!(
            a.focused_input().unwrap().text,
            "[#0072] Restore carts - preserve saved carts\n\n- Restore saved items\n- Test checkout retries",
            "{status}"
        );
        key(&mut a, K::Esc)?;
        press(&mut a, 'd')?;
        assert!(a.shipping.as_ref().unwrap().busy());
        edit(&mut a, "Manual\n- Keep me")?;
        wait(&mut a);
        assert_eq!(a.focused_input().unwrap().text, "Manual\n- Keep me");
        assert!(a.b.task().unwrap().approved.is_empty());
    }
    Ok(())
}

#[test]
#[cfg(feature = "fixtures")]
fn draft_distinguishes_overrides_from_a_discovered_default() -> Result<()> {
    let (mut a, repos) = setup(&["web"])?;
    let head = git(&repos[0].path, &["rev-parse", "HEAD"])?;
    let p = &mut a.cfg.providers[0];
    p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
    p.preferred_model = "mock".into();
    p.preferred_efforts.insert("mock".into(), "high".into());
    let selected = p.resolve(&a.cfg.routes[3]);
    review(&mut a)?;
    press(&mut a, 'a')?;
    check(&a, Stage::Consent);
    assert!(!a.shipping.as_ref().unwrap().busy());
    press(&mut a, 'n')?;
    check(&a, Stage::Edit);
    assert!(!a.shipping.as_ref().unwrap().busy());

    for task_override in [false, true] {
        key(&mut a, K::Esc)?;
        key(&mut a, K::Esc)?;
        a.cfg.agent_override = (!task_override).then(|| selected.clone());
        a.b.task_mut().unwrap().model_override = task_override.then(|| selected.clone());
        a.key(KeyEvent::new(K::Char('s'), M::CONTROL))?;
        press(&mut a, 'a')?;
        check(&a, Stage::Edit);
        wait(&mut a);
        assert!(
            a.shipping
                .as_ref()
                .unwrap()
                .status()
                .starts_with("Drafted by")
        );
        assert!(
            a.focused_input()
                .unwrap()
                .text
                .contains("preserve saved carts")
        );
        send(&mut a)?;
        wait(&mut a);
        check(&a, Stage::Confirm);
        assert_eq!(git(&repos[0].path, &["rev-parse", "HEAD"])?, head);
        press(&mut a, 'n')?;
        check(&a, Stage::Edit);
    }
    Ok(())
}
