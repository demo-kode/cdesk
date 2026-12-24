#![cfg(feature = "fixtures")]
use anyhow::Result;
use cdesk::{
    app::{App, External, Screen},
    data::{Settings, Workspace, save},
    setup::{self, Stage},
    ui,
};
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};
use ratatui::{Terminal, backend::TestBackend};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn fresh() -> Result<App> {
    // The fixture workspace owns a temporary home. Exercise real startup in it.
    let mut ws = Workspace::fixture()?;
    ws.fixture = false;
    App::new(ws)
}
fn key(app: &mut App, key: K) -> Result<()> {
    app.key(KeyEvent::new(key, M::NONE))
}
fn view(app: &App, width: u16, height: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
    term.draw(|f| ui::draw(f, app)).unwrap();
    term.backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect()
}
fn wait(app: &mut App) {
    let start = Instant::now();
    while app.background != 0 {
        app.drain();
        assert!(start.elapsed() < Duration::from_secs(6));
        thread::sleep(Duration::from_millis(10));
    }
}
fn set_path(app: &mut App, path: &str) -> Result<()> {
    key(app, K::Char('e'))?;
    app.key(KeyEvent::new(K::Char('a'), M::CONTROL))?;
    app.insert(path);
    key(app, K::Enter)
}
const CLI: &str = env!("CARGO_BIN_EXE_cdesk-fixture");

#[test]
fn grouped_picker_refresh_targets_the_highlight_and_preserves_other_groups() -> Result<()> {
    let mut app = fresh()?;
    key(&mut app, K::Esc)?;
    app.cfg.setup_complete = true;
    for (i, p) in app.cfg.providers.iter_mut().take(2).enumerate() {
        p.cli = CLI.into();
        p.auto = true;
        p.models = if i == 0 {
            vec!["first".into(), "second".into()]
        } else {
            vec!["other".into()]
        };
    }
    key(&mut app, K::Char('m'))?;
    key(&mut app, K::Enter)?;
    assert_eq!(app.screen, Screen::Picker);
    assert_eq!(app.list(), ["first", "second", "other"]);
    let refresh = KeyEvent::new(K::Char('r'), M::CONTROL);
    app.key(refresh)?;
    key(&mut app, K::End)?;
    wait(&mut app);
    assert_eq!(app.list(), ["mock", "other"]);
    assert_eq!(app.menu, 1);
    assert_eq!(app.model_choices()[app.menu].provider, Some(1));
    app.key(refresh)?;
    wait(&mut app);
    assert_eq!(app.list(), ["mock", "claude-mock"]);
    key(&mut app, K::Enter)?;
    assert_eq!(app.cfg.routes[0].provider, 1);
    assert_eq!(app.cfg.routes[0].name, "claude-mock");
    Ok(())
}

#[test]
fn loading_models_keeps_picks_by_id_and_allows_new_entries() -> Result<()> {
    let mut a = fresh()?;
    for k in [K::Esc, K::Esc, K::Down, K::Enter] {
        key(&mut a, k)?;
    }
    set_path(&mut a, CLI)?;
    let p = &mut a.cfg.providers[0];
    p.harness_excluded.insert("old-model".into());
    key(&mut a, K::Right)?;
    assert_eq!(a.background, 1);
    wait(&mut a);
    assert!(view(&a, 80, 24).contains("> [x] mock"));
    key(&mut a, K::Char(' '))?;
    assert!(view(&a, 80, 24).contains("> [ ] mock"));
    key(&mut a, K::Char('R'))?;
    wait(&mut a);
    assert!(view(&a, 80, 24).contains("> [ ] mock"));
    a.save()?;
    let saved = a.ws.settings()?;
    let p = &saved.providers[0];
    assert!(p.auto);
    assert!(!p.harness_allows("mock"));
    assert!(!p.harness_allows("old-model"));
    assert!(p.harness_allows("brand-new"));
    Ok(())
}

#[test]
fn refresh_shows_activity_only_on_the_selected_connection_and_ignores_stale_results() -> Result<()>
{
    let mut app = fresh()?;
    key(&mut app, K::Char('E'))?;
    assert!(app.form.is_some());
    key(&mut app, K::Esc)?;
    key(&mut app, K::Esc)?;
    for k in [K::Esc, K::Down, K::Enter] {
        key(&mut app, k)?;
    }
    assert_eq!(app.screen, Screen::Connections);
    set_path(&mut app, CLI)?;
    key(&mut app, K::Char('R'))?;
    key(&mut app, K::Char('r'))?;
    assert_eq!(app.background, 1);
    key(&mut app, K::Down)?;
    assert!(!view(&app, 80, 24).contains("Refreshing models"));
    key(&mut app, K::Up)?;
    assert!(view(&app, 52, 14).contains("Refreshing models"));
    wait(&mut app);
    assert_eq!(app.message, "Codex · Model list refreshed");
    assert!(!app.cfg.providers[0].models.is_empty());
    assert!(view(&app, 52, 14).contains("Refresh models"));

    key(&mut app, K::Char('R'))?;
    set_path(&mut app, "missing-test-cli")?;
    wait(&mut app);
    assert!(app.cfg.providers[0].models.is_empty());
    assert!(!app.message.contains("refreshed"));
    key(&mut app, K::Char('R'))?;
    wait(&mut app);
    assert!(app.message.starts_with("Codex · "));
    assert!(!app.message.contains("refreshed"));
    assert!(view(&app, 52, 14).contains("Refresh models"));
    Ok(())
}

#[test]
fn missing_cli_then_check_and_save_only_on_confirmation() -> Result<()> {
    let mut app = fresh()?;
    key(&mut app, K::Home)?;
    assert_eq!(app.screen, Screen::Setup);
    let screen = view(&app, 52, 14);
    for text in ["Codex", "Claude Code", "Agent setup", "Edit path", "Later"] {
        assert!(screen.contains(text), "{text} - {screen}");
    }
    set_path(&mut app, "cdesk-missing-cli-for-test")?;
    key(&mut app, K::Enter)?;
    assert!(view(&app, 52, 14).contains("developers.openai.com/codex/cli/"));
    assert_eq!(app.background, 0);
    assert!(!app.ws.settings_path().exists());
    set_path(&mut app, &format!("\"{CLI}\""))?;
    key(&mut app, K::Enter)?;
    wait(&mut app);
    let screen = view(&app, 52, 14);
    for text in ["Signed in", "mock", "High", "including PrePR", "Use CLI"] {
        assert!(screen.contains(text), "{text} - {screen}");
    }
    assert!(!app.ws.settings_path().exists());
    assert!(app.live.is_empty() && app.b.projects.is_empty());
    key(&mut app, K::Enter)?;
    assert_eq!(app.screen, Screen::Home);
    let saved = app.ws.settings()?;
    assert!(saved.setup_complete);
    assert_eq!(saved.providers[0].cli, CLI);
    assert_eq!(saved.providers[0].preferred_model, "mock");
    assert!(saved.routes.iter().all(|m| m.provider == 0));
    assert_eq!(saved.providers.iter().filter(|p| p.auto).count(), 1);
    Ok(())
}

#[test]
fn sign_in_is_explicit_and_uses_the_selected_vendor() -> Result<()> {
    for claude in [false, true] {
        let mut app = fresh()?;
        key(&mut app, if claude { K::End } else { K::Home })?;
        set_path(&mut app, CLI)?;
        fs::write(app.ws.home.join("needs-sign-in"), "test")?;
        key(&mut app, K::Enter)?;
        wait(&mut app);
        for (width, height) in [(52, 14), (80, 24)] {
            let prompt = view(&app, width, height);
            assert!(prompt.contains("Press Enter to sign in"), "{prompt}");
            assert!(!prompt.contains("claude auth login"));
            assert!(!prompt.contains("codex login"));
            assert!(!prompt.contains("Enter  Sign in"));
        }
        assert!(app.external.is_none());
        key(&mut app, K::Enter)?;
        let Some(External::Login(cli, kind, home)) = app.external.take() else {
            panic!()
        };
        assert_eq!(kind, claude);
        assert_eq!(cli, CLI);
        assert!(setup::login_command(&cli, kind, &home).status()?.success());
        app.login_finished(Ok(()));
        wait(&mut app);
        assert!(matches!(app.setup.as_ref().unwrap().stage, Stage::Ready));
        key(&mut app, K::Esc)?;
        assert_eq!(app.screen, Screen::Home);
        assert!(!app.ws.settings_path().exists());
        key(&mut app, K::Char('n'))?;
        assert_eq!(app.screen, Screen::Setup);
    }
    Ok(())
}

#[test]
fn late_checks_cannot_change_another_selection_or_save_settings() -> Result<()> {
    let mut app = fresh()?;
    set_path(&mut app, CLI)?;
    key(&mut app, K::Enter)?;
    key(&mut app, K::Esc)?;
    key(&mut app, K::Enter)?;
    wait(&mut app);
    assert!(matches!(app.setup.as_ref().unwrap().stage, Stage::Choose));
    assert!(!app.ws.settings_path().exists());
    Ok(())
}

#[test]
fn legacy_profile_and_recheck_preserve_routing_and_skip_first_run() -> Result<()> {
    let mut ws = Workspace::fixture()?;
    assert_eq!(App::new(Workspace::fixture()?)?.screen, Screen::Home);
    ws.fixture = false;
    let mut legacy = Settings::default();
    legacy.routes[4].provider = 1;
    legacy.providers[1].auto = true;
    let mut cfg = serde_json::to_value(&legacy)?;
    cfg.as_object_mut().unwrap().remove("setup_complete");
    save(&ws.settings_path(), &cfg)?;
    let mut app = App::new(ws)?;
    assert_eq!(app.screen, Screen::Home);
    for k in [K::Esc, K::Down, K::Enter, K::Enter] {
        key(&mut app, k)?;
    }
    assert_eq!(app.screen, Screen::Setup);
    set_path(&mut app, CLI)?;
    key(&mut app, K::Enter)?;
    wait(&mut app);
    key(&mut app, K::Enter)?;
    assert_eq!(app.screen, Screen::Connections);
    assert_eq!(app.cfg.routes, legacy.routes);
    assert!(app.cfg.providers[1].auto);
    assert_eq!(app.cfg.providers[0].cli, CLI);
    Ok(())
}
