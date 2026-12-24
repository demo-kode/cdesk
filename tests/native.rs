use anyhow::Result;
use cdesk::{
    app::{App, COLORS, Choice, Decision, FormKind, Screen},
    capture,
    data::*,
    preview,
    request::Request,
    review::{Doc, Review, Row, publish},
    ui, vcs,
};
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};
use ratatui::{Terminal, backend::TestBackend};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn key(app: &mut App, c: K) -> Result<()> {
    app.key(KeyEvent::new(c, M::NONE))
}
fn ch(app: &mut App, c: char) -> Result<()> {
    key(app, K::Char(c))
}
fn send(app: &mut App) -> Result<()> {
    app.key(KeyEvent::new(K::Enter, M::ALT))
}
fn fixture() -> Result<App> {
    App::new(Workspace::fixture()?)
}
fn wait(a: &mut App, condition: impl Fn(&App) -> bool) {
    let started = Instant::now();
    while !condition(a) {
        a.drain();
        assert!(
            started.elapsed() < Duration::from_secs(8),
            "Timeout {:?} {}",
            a.screen,
            a.message
        );
        thread::sleep(Duration::from_millis(10));
    }
}
fn render(a: &App, w: u16, h: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
    term.draw(|frame| ui::draw(frame, a)).unwrap();
    term.backend()
        .buffer()
        .content()
        .iter()
        .map(|c| c.symbol())
        .collect()
}
#[test]
fn right_alt_as_altgr_submits_without_changing_plain_enter_or_control_enter() -> Result<()> {
    let mut a = fixture()?;
    ch(&mut a, 'N')?;
    a.insert("One");
    key(&mut a, K::Enter)?;
    a.insert("Two");
    a.key(KeyEvent::new(K::Enter, M::CONTROL))?;
    assert_eq!(a.form.as_ref().unwrap().input.text, "One\nTwo");
    a.key(KeyEvent::new(K::Enter, M::CONTROL | M::ALT))?;
    assert!(a.form.is_none());
    assert_eq!(a.b.agent().unwrap().notes, ["One\nTwo"]);
    Ok(())
}
#[test]
fn reply_below_history_keeps_sidebar_and_block_caret_visible() -> Result<()> {
    use ratatui::style::Color;
    let mut a = fixture()?;
    a.b.agent_mut().unwrap().streaming = "Latest update".into();
    key(&mut a, K::Enter)?;
    assert!(a.composer().is_some());
    for (w, h) in [(52_u16, 14_u16), (80, 24), (168, 52)] {
        let mut term = Terminal::new(TestBackend::new(w, h))?;
        term.draw(|frame| ui::draw(frame, &a))?;
        let buf = term.backend().buffer();
        let x = (w / 3).clamp(30, 48) + 3;
        let y = h - 2 - (h / 5).clamp(2, 7);
        assert_eq!(buf[(x, y)].symbol(), ">");
        assert_eq!(buf[(x + 2, y)].bg, Color::Rgb(93, 248, 145));
        assert_eq!(buf[(2, 4)].fg, Color::Rgb(119, 255, 174));
        let view = render(&a, w, h);
        assert!(view.contains("Latest update"));
        assert!(view.contains("Alt+Enter  Send"));
        assert!(!view.contains("Message agent"));
    }
    a.insert("First line");
    key(&mut a, K::Enter)?;
    a.insert("second");
    key(&mut a, K::Left)?;
    let mut term = Terminal::new(TestBackend::new(80, 24))?;
    term.draw(|frame| ui::draw(frame, &a))?;
    let buf = term.backend().buffer();
    assert_eq!(buf[(33, 19)].symbol(), ">");
    assert_eq!(buf[(40, 19)].symbol(), "d");
    assert_eq!(buf[(40, 19)].bg, Color::Rgb(93, 248, 145));
    key(&mut a, K::Esc)?;
    assert!(a.form.is_none() && a.live.is_empty());
    Ok(())
}
#[test]
fn scroll_history_while_composing_and_send_multiline() -> Result<()> {
    let mut a = fixture()?;
    a.size = (80, 24);
    for i in 1..=12 {
        a.b.agent_mut()
            .unwrap()
            .post("agent", format!("Update {i}"));
    }
    let old_limit = a.history_limit();
    key(&mut a, K::Enter)?;
    assert_eq!(a.history_limit(), old_limit + 4);
    a.insert("First\nSecond\nThird\nFourth\nFifth\nLast");
    let before = a.composer().unwrap().input.cursor;
    key(&mut a, K::PageUp)?;
    assert_eq!(a.scroll, 10);
    assert_eq!(a.composer().unwrap().input.cursor, before);
    assert!(render(&a, 80, 24).contains("> Last"));
    key(&mut a, K::PageDown)?;
    assert_eq!(a.scroll, 0);
    let view = render(&a, 80, 24);
    assert!(view.contains("Update 12") && view.contains("> Last"));
    send(&mut a)?;
    assert!(a.form.is_none());
    assert_eq!(
        a.b.agent().unwrap().history.last().unwrap().text,
        "First\nSecond\nThird\nFourth\nFifth\nLast"
    );
    for (_, tx) in a.live.drain() {
        let _ = tx.send(cdesk::engine::Control::Stop);
    }
    Ok(())
}
#[test]
fn tasks_and_steering() -> Result<()> {
    let mut a = fixture()?;
    ch(&mut a, 'o')?;
    a.insert("Team");
    key(&mut a, K::F(2))?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.b.current().unwrap().color, 1);
    ch(&mut a, 'n')?;
    a.insert("Investigate progress");
    a.key(KeyEvent::new(K::Char('s'), M::CONTROL))?;
    assert_eq!(a.form.as_ref().unwrap().input.text, "Investigate progress");
    send(&mut a)?;
    assert_eq!(a.live.len(), 1);
    key(&mut a, K::Enter)?;
    a.insert("monitor and ask");
    assert!(a.composer().is_some());
    assert!(render(&a, 100, 30).contains("> monitor and ask"));
    send(&mut a)?;
    wait(&mut a, |a| !a.questions.is_empty());
    ch(&mut a, 'o')?;
    a.insert("Use my tests");
    send(&mut a)?;
    wait(&mut a, |a| a.live.is_empty());
    assert!(
        a.b.agent()
            .unwrap()
            .history
            .iter()
            .any(|m| m.text.contains("Use my tests"))
    );
    ch(&mut a, 'u')?;
    a.insert("Helper");
    key(&mut a, K::Enter)?;
    assert!(a.composer().is_some());
    assert!(render(&a, 100, 30).contains("Alt+Enter  Send"));
    key(&mut a, K::Esc)?;
    assert_eq!(a.b.task().unwrap().agents.len(), 2);
    ch(&mut a, 'N')?;
    a.insert("keep my note");
    send(&mut a)?;
    assert_eq!(a.b.agent().unwrap().notes, ["keep my note"]);
    key(&mut a, K::Delete)?;
    ch(&mut a, 'a')?;
    ch(&mut a, 'y')?;
    assert_eq!(a.b.task().unwrap().agents.len(), 1);
    ch(&mut a, 'U')?;
    assert_eq!(a.b.task().unwrap().agents.len(), 2);
    ch(&mut a, 'v')?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    assert!(a.b.task().is_none());
    ch(&mut a, 'z')?;
    assert!(a.b.task().unwrap().completed);
    ch(&mut a, 'v')?;
    assert!(render(&a, 100, 25).contains("> Reopen"));
    key(&mut a, K::Enter)?;
    assert!(!a.b.task().unwrap().finished());
    assert!(a.live.is_empty());
    Ok(())
}
#[test]
fn project_actions_work_with_or_without_a_task() -> Result<()> {
    let mut a = fixture()?;
    let initial = a.b.current().unwrap().clone();
    ch(&mut a, 'v')?;
    let menu = render(&a, 100, 25);
    for label in ["New project", "Edit project", "Remove project", "> Pause"] {
        assert!(menu.contains(label));
    }
    key(&mut a, K::Home)?;
    key(&mut a, K::Enter)?;
    a.insert("New team");
    key(&mut a, K::Enter)?;
    assert_eq!(a.b.current().unwrap().name, "New team");
    assert!(a.b.task().is_none());
    ch(&mut a, 'v')?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.form.as_ref().unwrap().kind, FormKind::EditProject);
    key(&mut a, K::F(2))?;
    a.insert(" A");
    key(&mut a, K::Enter)?;
    assert_eq!(a.b.current().unwrap().name, "New team A");
    assert_eq!(a.b.current().unwrap().color, 1);

    a.b.projects = vec![initial];
    a.b.tab = 0;
    let id = a.b.task().unwrap().uid.clone();
    for answer in ['n', 'y'] {
        ch(&mut a, 'v')?;
        key(&mut a, K::Home)?;
        key(&mut a, K::Down)?;
        key(&mut a, K::Down)?;
        key(&mut a, K::Enter)?;
        assert!(render(&a, 100, 25).contains("Worktrees stay on disk"));
        assert_eq!(a.b.task().unwrap().uid, id);
        ch(&mut a, answer)?;
    }
    assert!(a.b.projects.is_empty());
    ch(&mut a, 'v')?;
    let menu = render(&a, 52, 14);
    assert!(menu.contains("> New project") && menu.contains("Restore project"));
    assert!(!menu.contains("Remove project"));
    key(&mut a, K::End)?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.b.task().unwrap().uid, id);
    assert_eq!(a.screen, Screen::Home);
    Ok(())
}
#[test]
fn cancel_and_reopen_use_history_without_archive() -> Result<()> {
    let mut a = fixture()?;
    a.b.projects[0].tasks.truncate(1);
    let uid = a.b.task().unwrap().uid.clone();
    let before = a.b.agent().unwrap().history.len();
    ch(&mut a, 'v')?;
    let view = render(&a, 110, 25);
    assert!(!view.to_lowercase().contains("archive"));
    assert!(view.contains("> Pause") && view.contains("Complete") && view.contains("Cancel"));
    assert!(!view.contains("Restore worktrees"));
    assert!(!view.contains("Reopen") && !view.contains("Remove clean worktrees"));
    key(&mut a, K::Enter)?;
    ch(&mut a, 'v')?;
    assert!(render(&a, 110, 25).contains("> Resume"));
    key(&mut a, K::Down)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    ch(&mut a, 'n')?;
    assert!(!a.b.task().unwrap().cancelled);
    key(&mut a, K::Enter)?;
    ch(&mut a, 'y')?;
    assert_eq!(a.screen, Screen::Home);
    assert!(a.b.task().is_none() && a.b.rows().is_empty());
    assert!(render(&a, 110, 25).contains("z History"));
    assert!(a.b.template().projects[0].tasks.is_empty());
    ch(&mut a, 'z')?;
    let view = render(&a, 110, 25);
    assert!(view.contains("Cancelled  Prevent") && view.contains("z Hide history"));
    ch(&mut a, 'v')?;
    let view = render(&a, 110, 25);
    assert!(view.contains("> Reopen") && view.contains("Remove clean worktrees"));
    assert!(
        !view.contains("Resume")
            && !view.contains("Complete")
            && !view.contains("Restore worktrees")
    );
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    ch(&mut a, 'y')?;
    assert!(a.b.task().unwrap().cancelled);
    ch(&mut a, 'v')?;
    key(&mut a, K::Enter)?;
    assert!(a.message.contains("Restored 3 worktrees"));
    ch(&mut a, 'z')?;
    let t = a.b.task().unwrap();
    assert_eq!(t.uid, uid);
    assert!(!t.finished() && !t.paused && !a.b.show_history);
    assert_eq!(a.b.agent().unwrap().history.len(), before);
    assert!(a.live.is_empty());
    Ok(())
}
#[test]
fn old_archives_keep_original_outcomes_and_messages() -> Result<()> {
    let mut data = serde_json::to_value(Board::fixture())?;
    data.as_object_mut().unwrap().remove("show_history");
    data["completed"] = true.into();
    let tasks = data["projects"][0]["tasks"].as_array_mut().unwrap();
    tasks.truncate(3);
    for task in &mut *tasks {
        task["archived"] = true.into();
    }
    tasks[1]["completed"] = true.into();
    tasks[2]["cancelled"] = true.into();
    let mut b: Board = serde_json::from_value(data)?;
    b.recover()?;
    assert!(b.show_history);
    assert_eq!(b.rows().len(), 6);
    assert!(!b.projects[0].tasks[0].finished());
    assert_eq!(b.projects[0].tasks[0].agents[0].history.len(), 2);
    assert!(b.projects[0].tasks[1].completed && b.projects[0].tasks[2].cancelled);
    b.show_history = false;
    assert_eq!(b.rows(), vec![(0, 0)]);
    assert!(!serde_json::to_string(&b)?.contains("\"archived\""));
    Ok(())
}
#[test]
fn token_meter_uses_selected_context_and_fits_at_minimum_width() -> Result<()> {
    let mut a = fixture()?;
    let header = |a: &App, width| {
        render(a, width, 24)
            .chars()
            .take(width as usize)
            .collect::<String>()
    };
    for width in [52, 63, 64, 80, 90, 115, 168] {
        let s = header(&a, width);
        for label in ["CPU", "MEM", "GPU", "TOK", "1.7k/128k", "WK", "62%"] {
            assert!(s.contains(label), "{s}");
        }
    }
    assert!(!header(&a, 135).contains("% left"));
    let agent = a.b.agent_mut().unwrap();
    agent.tokens = 3_900_000;
    agent.context = ContextUsage {
        used: Some(60_000),
        limit: Some(80_000),
    };
    let name = agent.model.name.clone();
    a.cfg.providers[0].contexts.insert(name, 200_000);
    let filled = header(&a, 135);
    assert!(filled.contains("TOK ▓▓▓▓▒░   60k/80k"), "{filled}");
    assert!(filled.contains("WK ▓▓▓▒░     62%"), "{filled}");
    a.graphs.update((32, 50, Some(60)));
    assert!(header(&a, 135).contains("TOK ▓▓▓▓▒░   60k/80k"));
    key(&mut a, K::Down)?;
    assert!(!header(&a, 135).contains("60k/80k"));
    key(&mut a, K::Up)?;
    a.b.agent_mut().unwrap().context.limit = None;
    assert!(header(&a, 135).contains("TOK ▓░       60k/200k"));
    a.cfg.providers[0].contexts.clear();
    let s = header(&a, 135);
    assert!(s.contains("60k/--") && !s.contains("% left"));
    a.b.agent_mut().unwrap().select_model(Model {
        name: "another".into(),
        ..Default::default()
    });
    assert!(header(&a, 135).contains("--/--"));
    Ok(())
}
#[test]
fn weekly_meter_follows_provider_and_preserves_the_header() -> Result<()> {
    use cdesk::metrics::WeeklyUsage;
    let mut a = fixture()?;
    a.b.agent_mut().unwrap().model.provider = 1;
    assert_eq!(a.weekly_percent(), Some(38));
    a.cfg.providers[1].weekly = WeeklyUsage::new(97.0, Some(1));
    assert_eq!(a.weekly_percent(), None);
    let first = |app: &App, w| {
        render(app, w, 18)
            .chars()
            .take(w as usize)
            .collect::<String>()
    };
    assert!(first(&a, 140).ends_with(" --"));
    a.cfg.providers[1].weekly = WeeklyUsage::new(100.0, None);
    assert!(!serde_json::to_string(&a.cfg)?.contains("\"weekly\""));
    a.b.agent_mut().unwrap().context = ContextUsage {
        used: Some(99_800),
        limit: Some(99_900),
    };
    a.b.task_mut().unwrap().snapshot = Some(1);
    for v in [0, 15, 30, 45, 60, 75, 90, 100] {
        a.graphs.update((v, v, Some(v)));
    }
    for w in [52, 53, 59, 63, 67, 76, 80, 100, 108, 115, 135, 165] {
        let line = first(&a, w);
        assert_eq!(line.matches("100%").count(), 4, "{w} {line}");
        assert!(line.contains("99.8k/99.9k"), "{w} {line}");
        if w >= 108 {
            assert!(line.contains("PrePR"), "{w} {line}");
        }
    }
    assert_eq!(first(&a, 165).matches("▁▂▃▄▅▆▇█").count(), 3);
    Ok(())
}
#[test]
fn saved_context_is_independent_of_running_total() -> Result<()> {
    let legacy: Agent = serde_json::from_str(r#"{"tokens":350000}"#)?;
    assert_eq!(legacy.context, ContextUsage::default());
    let mut agent = Agent {
        context: ContextUsage::fixture(25_000),
        ..legacy
    };
    let restored: Agent = serde_json::from_slice(&serde_json::to_vec(&agent)?)?;
    assert_eq!(restored.context, agent.context);
    agent.reset();
    assert_eq!(agent.context, ContextUsage::default());
    Ok(())
}
#[test]
fn project_tabs_have_a_blank_row_above_and_below() -> Result<()> {
    let mut a = fixture()?;
    for (w, h) in [(52, 14), (80, 24), (168, 52)] {
        let mut term = Terminal::new(TestBackend::new(w, h))?;
        term.draw(|frame| ui::draw(frame, &a))?;
        let buf = term.backend().buffer();
        for x in 0..w {
            assert_eq!(buf[(x, 1)].symbol(), " ");
            assert_eq!(buf[(x, 1)], buf[(x, 3)]);
        }
        assert_ne!(buf[(2, 1)].bg, buf[(2, 2)].bg);
    }
    ch(&mut a, 'm')?;
    key(&mut a, K::End)?;
    assert!(render(&a, 52, 14).contains("> Monitor"));
    Ok(())
}
#[test]
fn project_tabs_grow_with_names_and_keep_short_names_compact() -> Result<()> {
    let mut a = fixture()?;
    let row = |a: &App, width: u16| -> Result<String> {
        let mut term = Terminal::new(TestBackend::new(width, 24))?;
        term.draw(|frame| ui::draw(frame, a))?;
        let buf = term.backend().buffer();
        Ok((0..width).map(|x| buf[(x, 2)].symbol()).collect())
    };
    let six = row(&a, 108)?;
    for p in &a.b.projects {
        assert!(six.contains(&p.name), "{six}");
    }
    a.b.projects.truncate(2);
    a.b.projects[0].name = "API".into();
    a.b.projects[1].name = "Infrastructure tools".into();
    let two = row(&a, 180)?;
    assert!(
        two.chars()
            .skip(13)
            .collect::<String>()
            .starts_with("2 Infrastructure tools")
    );
    assert_eq!(two, row(&a, 80)? + &" ".repeat(100));
    a.b.projects[1].name = "Idle Fighter Dungeon Game".into();
    assert!(row(&a, 52)?.contains("2 Idle Fighter Dungeon Game "));

    a.b.projects[0].name = "Infrastructure and deployment tools".into();
    let narrow = row(&a, 52)?;
    assert!(narrow.contains("1 Infra") && narrow.contains("2 Idle"));
    assert_eq!(narrow.matches('…').count(), 2);
    let wide = row(&a, 80)?;
    for p in &a.b.projects {
        assert!(wide.contains(&p.name), "{wide}");
    }

    a.b.projects.truncate(1);
    assert!(row(&a, 52)?.contains("1 Infrastructure and deployment tools "));
    Ok(())
}
#[test]
fn crowded_project_tabs_keep_shortcuts_badges_and_selection_visible() -> Result<()> {
    let mut a = fixture()?;
    a.b.projects = (0..10)
        .map(|i| Project {
            name: format!("Work{i} repository"),
            ..Default::default()
        })
        .collect();
    let mut term = Terminal::new(TestBackend::new(131, 24))?;
    term.draw(|frame| ui::draw(frame, &a))?;
    let buf = term.backend().buffer();
    for i in 0..10 {
        assert_eq!(buf[(2 + i * 13, 2)].symbol(), ((i + 1) % 10).to_string());
        assert_eq!(buf[(8 + i * 13, 2)].symbol(), "…");
    }
    a.b.projects[9].name = "Last".into();
    ch(&mut a, '0')?;
    assert_eq!(a.b.tab, 9);
    assert!(render(&a, 52, 14).contains("0 Last"));
    Ok(())
}
#[test]
fn project_dots_count_only_running_agents() -> Result<()> {
    let mut a = fixture()?;
    a.b.projects.truncate(1);
    a.b.projects[0].tasks.truncate(1);
    let task = &mut a.b.projects[0].tasks[0];
    task.agents[0].status = State::Waiting;
    for (n, symbol) in [" ", "⠁", "⠃", "⠇", "⠏", "⠟", "⠿", "⡿", "⣿", "*"]
        .iter()
        .enumerate()
    {
        if n > 0 {
            let mut agent = Agent::new("Worker", Model::default());
            agent.status = State::Running;
            a.b.projects[0].tasks[0].agents.push(agent);
        }
        let mut term = Terminal::new(TestBackend::new(80, 24))?;
        term.draw(|frame| ui::draw(frame, &a))?;
        assert_eq!(term.backend().buffer()[(14, 2)].symbol(), *symbol);
    }
    Ok(())
}
#[test]
fn retired_board_keys_and_deliberate_settings_changes() -> Result<()> {
    let mut a = fixture()?;
    let id = a.b.agent().unwrap().id.clone();
    for c in ['b', 'i', 'h', 'f', 'x', 'R', '='] {
        ch(&mut a, c)?;
    }
    key(&mut a, K::F(4))?;
    key(&mut a, K::F(5))?;
    assert_eq!(a.screen, Screen::Home);
    assert_eq!(a.b.agent().unwrap().id, id);
    assert!(a.questions.is_empty() && a.form.is_none());
    assert_eq!((a.cfg.badge, a.cfg.marker), (0, 0));
    ch(&mut a, '?')?;
    assert_eq!(a.screen, Screen::Help);
    key(&mut a, K::Esc)?;
    key(&mut a, K::Esc)?;
    send(&mut a)?;
    assert_eq!(a.screen, Screen::Menu);
    key(&mut a, K::Enter)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Right)?;
    send(&mut a)?;
    assert_eq!(a.cfg.marker, 0);
    key(&mut a, K::Enter)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Right)?;
    assert_eq!(a.cfg.badge, 0);
    key(&mut a, K::Enter)?;
    assert_eq!((a.cfg.badge, a.cfg.marker), (1, 1));
    key(&mut a, K::End)?;
    assert_eq!(a.settings_items()[a.menu], "Harness subtasks");
    assert_eq!(a.b.agent().unwrap().id, id);
    assert!(a.questions.is_empty());
    Ok(())
}
#[test]
fn keyboard_reset_is_explicit_and_scoped() -> Result<()> {
    let mut a = fixture()?;
    a.cfg.keys.insert("Project".into(), "q".into());
    a.cfg.review_keys.insert("Toggle tests".into(), "k".into());
    a.screen = Screen::Keys;
    key(&mut a, K::Backspace)?;
    assert_eq!(a.cfg.keys["Project"], "q");
    key(&mut a, K::End)?;
    key(&mut a, K::Enter)?;
    assert!(a.questions.front().unwrap().request.approval);
    key(&mut a, K::Esc)?;
    assert_eq!(a.cfg.keys["Project"], "q");
    key(&mut a, K::Enter)?;
    ch(&mut a, 'y')?;
    assert_eq!(a.cfg.keys["Project"], "o");
    assert_eq!(a.cfg.review_keys["Toggle tests"], "k");
    Ok(())
}
#[test]
fn former_shortcuts_do_not_clear_drafts_or_select_models() -> Result<()> {
    let mut a = fixture()?;
    key(&mut a, K::Enter)?;
    a.insert("Preserve my draft");
    let clear = KeyEvent::new(K::Char('u'), M::CONTROL);
    a.key(clear)?;
    assert_eq!(a.composer().unwrap().input.text, "Preserve my draft");
    key(&mut a, K::Esc)?;
    ch(&mut a, 'm')?;
    ch(&mut a, 'm')?;
    ch(&mut a, 'c')?;
    assert_eq!(a.screen, Screen::Models);
    key(&mut a, K::Enter)?;
    ch(&mut a, 'g')?;
    a.key(clear)?;
    assert!(a.focused_input().is_none());
    send(&mut a)?;
    assert_eq!(a.screen, Screen::Picker);
    assert_eq!(a.cfg.routes[0], Model::default());
    key(&mut a, K::Enter)?;
    assert_eq!(a.screen, Screen::Models);
    key(&mut a, K::Esc)?;
    ch(&mut a, 'p')?;
    ch(&mut a, 'e')?;
    assert!(a.form.is_none());
    key(&mut a, K::Enter)?;
    assert_eq!(a.form.as_ref().unwrap().kind, FormKind::Plan);
    Ok(())
}
#[test]
fn prepr_keeps_direct_controls_and_ignores_retired_aliases() -> Result<()> {
    let mut a = fixture()?;
    ch(&mut a, 'r')?;
    wait(&mut a, |a| a.screen == Screen::Review);
    let mode = a.rev.as_ref().unwrap().mode;
    for c in ['r', 'm', 'j', 'X'] {
        ch(&mut a, c)?;
    }
    assert_eq!(a.screen, Screen::Review);
    let r = a.rev.as_ref().unwrap();
    assert!(r.files_focus);
    assert_eq!((r.mode, r.pos), (mode, 0));
    key(&mut a, K::Down)?;
    ch(&mut a, 'k')?;
    assert_eq!(a.rev.as_ref().unwrap().pos, 1);
    for k in [K::Enter, K::Tab, K::BackTab, K::Left] {
        key(&mut a, k)?;
        assert!(a.rev.as_ref().unwrap().files_focus && a.form.is_none());
    }
    let view = render(&a, 120, 30);
    assert!(view.contains("t  Tests") && !view.contains("Right  Code"));
    key(&mut a, K::Right)?;
    ch(&mut a, 'f')?;
    assert!(!a.rev.as_ref().unwrap().files_focus);
    key(&mut a, K::Tab)?;
    assert!(!a.rev.as_ref().unwrap().files_focus);
    key(&mut a, K::Left)?;
    assert!(a.rev.as_ref().unwrap().files_focus);
    ch(&mut a, '3')?;
    assert_eq!(a.rev.as_ref().unwrap().mode, 2);
    Ok(())
}
#[test]
fn prepr_arrows_follow_visible_columns_and_preserve_the_comment_target() -> Result<()> {
    let mut a = fixture()?;
    ch(&mut a, 'r')?;
    wait(&mut a, |a| a.screen == Screen::Review);
    ch(&mut a, '1')?;
    for side in ["old", "new"] {
        key(&mut a, K::Right)?;
        let r = a.rev.as_ref().unwrap();
        assert!(!r.files_focus);
        assert_eq!(r.doc.anchor(), (side, 61));
        let view = render(&a, 120, 30);
        assert!(view.contains("Enter  Comment"));
        assert!(!view.contains("Left  ") && !view.contains("Right  "));
        key(&mut a, K::Enter)?;
        assert!(a.composer().unwrap().title.contains(side));
        a.insert("ac");
        key(&mut a, K::Left)?;
        a.insert("b");
        key(&mut a, K::Right)?;
        assert_eq!(a.composer().unwrap().input.text, "abc");
        assert_eq!(a.rev.as_ref().unwrap().doc.anchor(), (side, 61));
        key(&mut a, K::Esc)?;
    }
    key(&mut a, K::Left)?;
    assert_eq!(a.rev.as_ref().unwrap().doc.anchor(), ("old", 61));
    key(&mut a, K::Left)?;
    assert!(a.rev.as_ref().unwrap().files_focus);
    key(&mut a, K::Right)?;
    key(&mut a, K::Down)?;
    assert_eq!(a.rev.as_ref().unwrap().doc.anchor(), ("new", 62));
    key(&mut a, K::Left)?;
    assert!(a.rev.as_ref().unwrap().files_focus);
    key(&mut a, K::Right)?;
    assert_eq!(a.rev.as_ref().unwrap().doc.anchor(), ("new", 62));
    key(&mut a, K::Left)?;
    for mode in ['2', '3'] {
        ch(&mut a, mode)?;
        key(&mut a, K::Right)?;
        assert!(!a.rev.as_ref().unwrap().files_focus);
        key(&mut a, K::Up)?;
        assert_eq!(a.rev.as_ref().unwrap().pos, 0);
        key(&mut a, K::Left)?;
        assert!(a.rev.as_ref().unwrap().files_focus);
    }
    key(&mut a, K::Down)?;
    assert_eq!(a.rev.as_ref().unwrap().pos, 1);
    Ok(())
}
#[test]
fn legacy_bindings_keep_user_choices_and_release_obsolete_keys() -> Result<()> {
    let a = fixture()?;
    let mut cfg = Settings::default();
    cfg.keys.insert("Badges".into(), "q".into());
    cfg.keys.remove("Task history");
    cfg.keys.insert("Show complete".into(), "j".into());
    cfg.keys.insert("Task".into(), "y".into());
    cfg.review_keys.insert("Focus files".into(), "w".into());
    cfg.review_keys.insert("Viewed".into(), "z".into());
    save(&a.ws.home.join("settings.json"), &cfg)?;
    let loaded = a.ws.settings()?;
    assert!(!loaded.keys.contains_key("Badges"));
    assert_eq!(loaded.keys["Task history"], "j");
    assert!(!loaded.keys.contains_key("Show complete"));
    assert!(!loaded.review_keys.contains_key("Focus files"));
    assert_eq!(loaded.keys["Task"], "y");
    assert_eq!(loaded.review_keys["Viewed"], "z");
    Ok(())
}
#[test]
fn keyboard_and_models() -> Result<()> {
    let mut a = fixture()?;
    ch(&mut a, 'w')?;
    ch(&mut a, 'd')?;
    assert_eq!(a.screen, Screen::Home);
    ch(&mut a, 'm')?;
    key(&mut a, K::Right)?;
    assert_eq!(a.cfg.routes[0].effort, "high");
    assert!(a.cfg.routes[3].effort.is_empty());
    key(&mut a, K::Home)?;
    key(&mut a, K::Enter)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    assert!(a.cfg.agent_override.is_some());
    key(&mut a, K::Esc)?;
    a.key(KeyEvent::new(K::F(2), M::SHIFT))?;
    assert_eq!(a.form.as_ref().unwrap().kind, FormKind::Rename);
    key(&mut a, K::Esc)?;
    key(&mut a, K::Esc)?;
    assert_eq!(a.screen, Screen::Menu);
    key(&mut a, K::Enter)?;
    key(&mut a, K::Enter)?;
    key(&mut a, K::Enter)?;
    ch(&mut a, 'q')?;
    assert_eq!(a.cfg.keys["Project"], "q");
    for _ in 0..6 {
        key(&mut a, K::Esc)?
    }
    assert!(!a.exit);
    Ok(())
}
#[test]
fn overrides_apply_across_tasks_and_prepr_and_can_be_cleared() -> Result<()> {
    let assert_disabled = |a: &App| {
        let screen = render(a, 110, 26);
        let (_, row) = screen.split_once("> Agent Override").unwrap();
        let rest = row
            .chars()
            .take(110 - "  > Agent Override".len())
            .collect::<String>();
        assert_eq!(rest.trim(), "Disabled");
        assert!(!screen.contains("CLI subscription"));
    };
    let mut a = fixture()?;
    key(&mut a, K::Esc)?;
    assert!(cdesk::app::MENU.contains(&"Models"));
    assert!(!a.settings_items().contains(&"Models"));
    for _ in 0..2 {
        key(&mut a, K::Down)?;
    }
    key(&mut a, K::Enter)?;
    assert_eq!(a.screen, Screen::Models);
    assert_disabled(&a);
    key(&mut a, K::Enter)?;
    assert_eq!(a.list()[0], "Disabled");
    for _ in 0..3 {
        key(&mut a, K::Down)?;
    }
    key(&mut a, K::Enter)?;
    let global = a.cfg.agent_override.clone().unwrap();
    assert_eq!(global.name, "gpt-5.4");
    assert_eq!(global.provider, 0);
    let screen = render(&a, 110, 26);
    assert!(screen.contains("All tasks") && screen.contains("CLI subscription"));
    key(&mut a, K::Esc)?;
    assert_eq!((a.screen, a.menu), (Screen::Menu, 2));
    key(&mut a, K::Esc)?;
    ch(&mut a, 'v')?;
    key(&mut a, K::End)?;
    key(&mut a, K::Up)?;
    assert!(render(&a, 110, 26).contains("> Model override"));
    key(&mut a, K::Enter)?;
    key(&mut a, K::Tab)?;
    key(&mut a, K::Esc)?;
    assert_eq!(a.screen, Screen::Actions);
    assert!(a.b.task().unwrap().model_override.is_none());
    key(&mut a, K::Enter)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    key(&mut a, K::Right)?;
    let local = a.b.task().unwrap().model_override.clone().unwrap();
    assert_eq!(local.name, "gpt-5-mini");
    assert_eq!(local.effort, "high");
    assert_eq!(a.cfg.agent_override.as_ref(), Some(&global));
    assert_eq!(
        a.b.projects[1].tasks[0].effective_override(&a.cfg),
        Some(&global)
    );
    assert_eq!(
        a.b.template().task().unwrap().model_override.as_ref(),
        Some(&local)
    );
    a.ws.fixture = false;
    a.save()?;
    assert_eq!(
        a.ws.board()?.task().unwrap().model_override.as_ref(),
        Some(&local)
    );
    assert_eq!(a.ws.settings()?.agent_override.as_ref(), Some(&global));
    a.ws.fixture = true;
    key(&mut a, K::Esc)?;
    ch(&mut a, 'u')?;
    a.insert("Auditor");
    send(&mut a)?;
    let t = a.b.task().unwrap();
    assert!(
        t.agents
            .iter()
            .all(|agent| a.shown_model(t, agent) == &local)
    );
    key(&mut a, K::Esc)?;
    ch(&mut a, 'r')?;
    wait(&mut a, |a| a.screen == Screen::Review);
    ch(&mut a, 'F')?;
    assert!(a.form.as_ref().unwrap().title.contains("gpt-5-mini  High"));
    a.insert("Review this");
    send(&mut a)?;
    ch(&mut a, 'A')?;
    assert!(a.b.agent().unwrap().reviewer);
    assert_eq!(a.b.agent().unwrap().model, local);
    ch(&mut a, 'v')?;
    key(&mut a, K::End)?;
    key(&mut a, K::Up)?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.list()[0], "Use Settings");
    key(&mut a, K::Enter)?;
    assert!(a.b.task().unwrap().model_override.is_none());
    assert_eq!(
        a.b.task().unwrap().effective_override(&a.cfg),
        Some(&global)
    );
    assert_eq!(a.b.agent().unwrap().model, local);
    key(&mut a, K::Esc)?;
    ch(&mut a, 'm')?;
    key(&mut a, K::Enter)?;
    key(&mut a, K::Enter)?;
    assert!(a.cfg.agent_override.is_none());
    assert_disabled(&a);
    assert!(a.b.task().unwrap().effective_override(&a.cfg).is_none());
    for tx in a.live.values() {
        let _ = tx.send(cdesk::engine::Control::Stop);
    }
    Ok(())
}
#[test]
fn draft_model_picker_preserves_input_and_is_scoped_to_the_new_task() -> Result<()> {
    let mut a = fixture()?;
    let global = Model {
        provider: 0,
        name: "gpt-5.4".into(),
        effort: "low".into(),
    };
    a.cfg.agent_override = Some(global.clone());
    let count = a.b.projects[a.b.tab].tasks.len();
    ch(&mut a, 'n')?;
    a.insert("Check retries");
    key(&mut a, K::Left)?;
    key(&mut a, K::F(2))?;
    let view = render(&a, 90, 24);
    for expected in ["Agent Override", "F3  Model", "gpt-5.4", "Low"] {
        assert!(view.contains(expected), "{expected}");
    }
    key(&mut a, K::F(3))?;
    let picker = render(&a, 90, 24);
    assert!(picker.contains("New task") && picker.contains("Use Settings"));
    key(&mut a, K::Tab)?;
    ch(&mut a, 's')?;
    send(&mut a)?;
    assert!(a.picking_new_task_model());
    key(&mut a, K::Esc)?;
    let f = a.form.as_ref().unwrap();
    assert_eq!(
        (f.input.text.as_str(), f.input.cursor, f.color),
        ("Check retries", 12, 1)
    );
    assert!(f.model_override.is_none());
    key(&mut a, K::F(3))?;
    key(&mut a, K::Tab)?;
    key(&mut a, K::Tab)?;
    assert_eq!(a.list()[a.menu], "claude-sonnet-4");
    key(&mut a, K::Enter)?;
    key(&mut a, K::F(4))?;
    let view = render(&a, 90, 24);
    for expected in ["This task only", "claude-sonnet-4", "F4  Effort", "High"] {
        assert!(view.contains(expected), "{expected}");
    }
    assert!(a.live.is_empty());
    assert_eq!(a.b.projects[a.b.tab].tasks.len(), count);
    assert!(a.b.task().unwrap().model_override.is_none());
    assert_eq!(a.cfg.agent_override.as_ref(), Some(&global));
    key(&mut a, K::F(3))?;
    key(&mut a, K::Enter)?; // Use Settings
    let f = a.form.as_ref().unwrap();
    assert!(f.model_override.is_none());
    assert_eq!(f.starting_model(&a.cfg), &global);
    key(&mut a, K::Esc)?;
    assert!(a.form.is_none());
    Ok(())
}
#[test]
#[cfg(feature = "fixtures")]
fn first_request_uses_the_draft_override_instead_of_the_global_model() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = fixture()?;
    a.b = Board::default();
    a.ws.fixture = false;
    a.ws.root = temp.path().to_owned();
    let p = &mut a.cfg.providers[0];
    p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
    *p = cdesk::engine::catalog(&a.ws.home, p)?;
    p.auto = false;
    a.cfg.agent_override = Some(Model {
        provider: 0,
        name: "other".into(),
        effort: "low".into(),
    });
    ch(&mut a, 'n')?;
    a.insert("direct-check");
    key(&mut a, K::F(3))?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    assert!(a.live.is_empty() && a.b.projects.is_empty() && a.questions.is_empty());
    send(&mut a)?;
    let selected = Model {
        provider: 0,
        name: "mock".into(),
        effort: "high".into(),
    };
    assert_eq!(a.b.task().unwrap().model_override.as_ref(), Some(&selected));
    assert_eq!(a.b.agent().unwrap().model, selected);
    wait(&mut a, |a| !a.questions.is_empty() || a.live.is_empty());
    let view = render(&a, 100, 32);
    for expected in [
        "work on this task directly?",
        "Model   mock",
        "Effort  High",
    ] {
        assert!(view.contains(expected), "{expected}");
    }
    ch(&mut a, 'y')?;
    wait(&mut a, |a| a.live.is_empty());
    let agent = a.b.agent().unwrap();
    assert_eq!(agent.status, State::Done, "{:?}", agent.history.last());
    assert_eq!(agent.history.last().unwrap().text, "Direct model completed");
    assert_eq!(a.cfg.agent_override.unwrap().name, "other");
    Ok(())
}
#[test]
#[cfg(feature = "fixtures")]
fn excluded_defaults_and_specialists_fall_back_with_consent_but_review_and_overrides_still_work()
-> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = fixture()?;
    a.ws.fixture = false;
    a.ws.root = temp.path().to_owned();
    let p = &mut a.cfg.providers[0];
    p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
    p.models = vec!["excluded".into(), "mock".into()];
    p.preferred_model = "excluded".into();
    p.harness_excluded.insert("excluded".into());
    let grant = cdesk::secrets::key_id(p);
    a.b.task_mut().unwrap().approved.push(grant);
    let launch = |app: &mut App, text: &str| -> Result<()> {
        key(app, K::Enter)?;
        app.insert(text);
        send(app)?;
        wait(app, |a| !a.questions.is_empty() || a.live.is_empty());
        Ok(())
    };
    launch(&mut a, "one request")?;
    assert!(render(&a, 100, 32).contains("Fallback model"));
    assert_eq!(a.b.agent().unwrap().model.name, "mock");
    ch(&mut a, 'y')?;
    wait(&mut a, |a| a.live.is_empty());
    assert_eq!(a.b.agent().unwrap().status, State::Done);

    a.cfg.routes[0].name = "mock".into();
    a.cfg.routes[4].name = "excluded".into();
    launch(&mut a, "delegate")?;
    let screen = render(&a, 100, 32);
    assert!(
        screen.contains("Fallback model") && screen.contains("run tests"),
        "{screen}"
    );
    ch(&mut a, 'y')?;
    wait(&mut a, |a| a.live.is_empty());
    assert!(
        a.b.agent()
            .unwrap()
            .history
            .iter()
            .any(|m| m.text == "Specialist passed")
    );

    a.cfg.providers[0].harness_excluded.insert("mock".into());
    launch(&mut a, "nothing allowed")?;
    assert_eq!(a.b.agent().unwrap().status, State::Interrupted);
    assert!(
        a.b.agent()
            .unwrap()
            .history
            .last()
            .unwrap()
            .text
            .contains("Enable a provider and model")
    );
    a.cfg.providers[0].preferred_model.clear();
    launch(&mut a, "unresolved default must not bypass the selection")?;
    assert_eq!(a.b.agent().unwrap().status, State::Interrupted);

    a.cfg.routes[3].name = "mock".into();
    a.b.agent_mut().unwrap().reviewer = true;
    launch(&mut a, "review")?;
    assert_eq!(a.b.agent().unwrap().status, State::Done);
    a.b.agent_mut().unwrap().reviewer = false;
    a.cfg.agent_override = Some(a.cfg.routes[0].clone());
    launch(&mut a, "override")?;
    assert_eq!(a.b.agent().unwrap().status, State::Done);
    Ok(())
}

#[test]
#[cfg(feature = "fixtures")]
fn provider_cannot_substitute_an_excluded_model_at_thread_start() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = fixture()?;
    a.ws.fixture = false;
    a.ws.root = temp.path().to_owned();
    let p = &mut a.cfg.providers[0];
    p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
    p.harness_excluded.insert("mock".into());
    let grant = cdesk::secrets::key_id(p);
    a.b.task_mut().unwrap().approved.push(grant);
    key(&mut a, K::Enter)?;
    a.insert("must never reach turn/start");
    send(&mut a)?;
    wait(&mut a, |a| a.live.is_empty());
    let agent = a.b.agent().unwrap();
    assert_eq!(agent.status, State::Interrupted);
    assert!(
        agent
            .history
            .last()
            .unwrap()
            .text
            .contains("disabled for the harness")
    );
    Ok(())
}

#[test]
#[cfg(feature = "fixtures")]
fn direct_model_skips_lead_delegation_and_fallback() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = fixture()?;
    a.ws.fixture = false;
    a.ws.root = temp.path().to_owned();
    let p = &mut a.cfg.providers[0];
    p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
    p.auto = false;
    a.b.task_mut()
        .unwrap()
        .approved
        .push(cdesk::secrets::key_id(p));
    let fixed = Model {
        provider: 0,
        name: "mock".into(),
        effort: "high".into(),
    };
    a.cfg.agent_override = Some(Model {
        provider: 1,
        name: "other".into(),
        effort: String::new(),
    });
    a.b.task_mut().unwrap().model_override = Some(fixed.clone());
    for reviewer in [false, true] {
        a.b.agent_mut().unwrap().reviewer = reviewer;
        key(&mut a, K::Enter)?;
        a.insert("direct-check");
        send(&mut a)?;
        wait(&mut a, |a| a.live.is_empty());
        let agent = a.b.agent().unwrap();
        assert_eq!(agent.status, State::Done, "{:?}", agent.history.last());
        assert_eq!(agent.model, fixed);
        assert_eq!(agent.history.last().unwrap().text, "Direct model completed");
    }
    a.b.agent_mut().unwrap().reviewer = false;
    a.b.task_mut().unwrap().model_override = None;
    a.cfg.agent_override = Some(fixed.clone());
    key(&mut a, K::Enter)?;
    a.insert("delegate");
    send(&mut a)?;
    wait(&mut a, |a| a.live.is_empty());
    let agent = a.b.agent().unwrap();
    assert_eq!(agent.status, State::Interrupted);
    assert!(
        agent
            .history
            .last()
            .unwrap()
            .text
            .contains("Delegation is disabled")
    );
    assert!(!agent.history.iter().any(|m| m.text == "Specialist passed"));
    a.cfg.providers[0].auto = true;
    a.cfg.providers[1].limited_until = u64::MAX;
    a.cfg.agent_override = Some(Model {
        provider: 1,
        ..fixed
    });
    key(&mut a, K::Enter)?;
    a.insert("must not fall back");
    send(&mut a)?;
    wait(&mut a, |a| a.live.is_empty());
    let agent = a.b.agent().unwrap();
    assert_eq!(agent.status, State::Interrupted);
    assert!(
        agent
            .history
            .last()
            .unwrap()
            .text
            .contains("Account usage limit reached")
    );
    Ok(())
}
#[test]
fn models_persist_when_leaving_each_row() -> Result<()> {
    let mut a = fixture()?;
    // Exercise the real save path in the fixture's private temporary directory.
    a.ws.fixture = false;
    a.cfg.providers[0]
        .preferred_efforts
        .insert("gpt-5-mini".into(), "medium".into());
    ch(&mut a, 'm')?;
    key(&mut a, K::Enter)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.cfg.routes[0].name, "gpt-5-mini");
    assert_eq!(a.cfg.routes[0].effort, "medium");
    key(&mut a, K::Right)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Esc)?;
    assert_eq!(a.cfg.routes[1], Model::default());
    key(&mut a, K::Home)?;
    key(&mut a, K::Enter)?;
    for _ in 0..3 {
        key(&mut a, K::Down)?;
    }
    key(&mut a, K::Enter)?;
    let settings = a.ws.home.join("settings.json");
    wait(&mut a, |_| settings.exists());
    let saved = a.ws.settings()?;
    assert_eq!(saved.routes[0].name, "gpt-5-mini");
    assert_eq!(saved.routes[0].effort, "high");
    assert_eq!(saved.routes[1], Model::default());
    assert_eq!(saved.agent_override.as_ref().unwrap().provider, 0);
    assert_eq!(saved.agent_override.as_ref().unwrap().name, "gpt-5.4");
    Ok(())
}
const QUESTION: &str = "What would you like me to evaluate, and which repository or feature should I focus on?\n\n- Code quality and architecture\n- Bugs and correctness\n- Test coverage and performance\n- Overall project assessment";
#[test]
fn bullet_question_shortcuts_and_other() -> Result<()> {
    let mut a = fixture()?;
    let agent = a.b.agent_mut().unwrap();
    agent.status = State::Waiting;
    agent.post("agent", QUESTION);
    key(&mut a, K::Enter)?;
    let request = &a.questions.front().unwrap().request;
    assert_eq!(request.options.len(), 4);
    assert!(!request.prompt.contains("Bugs"));
    assert_eq!(request.key(3), Some('d'));
    for (width, height) in [(80, 24), (170, 48)] {
        let view = render(&a, width, height);
        for text in [
            "[A] Code quality",
            "[B] Bugs and correctness",
            "[C] Test coverage",
            "[D] Overall project",
            "[O] Other",
            "Model   gpt-5.3-codex",
            "Effort  High",
        ] {
            assert!(view.contains(text), "{text}");
        }
        assert!(!view.contains("Up / Down to scroll"));
    }
    ch(&mut a, 'o')?;
    a.insert("Focus on tests");
    let view = render(&a, 80, 24);
    for text in ["> Focus on tests", "What would", "Alt+Enter  Send"] {
        assert!(view.contains(text));
    }
    key(&mut a, K::Esc)?;
    assert!(a.form.is_none());
    ch(&mut a, 'B')?;
    assert_eq!(
        a.b.agent().unwrap().history.last().unwrap().text,
        "Bugs and correctness"
    );
    assert!(a.questions.is_empty());
    Ok(())
}
#[test]
fn missed_question_reopens_once_and_keeps_progress_out_of_choices() -> Result<()> {
    let mut ws = Workspace::fixture()?;
    ws.fixture = false;
    save(&ws.settings_path(), &Settings::default())?;
    let mut task = Task::new("Build", Model::default());
    let report = "Checks completed.\n- Tests passed\n- Build blocked";
    let question = "How should I create the new repository?\nA) Create locally\nB) I will create it\nC) Keep the plan";
    for name in ["answered", "example", "tool"] {
        task.agents.push(Agent::new(name, Model::default()));
    }
    for a in &mut task.agents {
        a.status = State::Done;
        a.post("agent", format!("{report}\n\nNEEDS_INPUT\r\n{question}"));
    }
    task.agents[1].post("you", "Keep the plan");
    task.agents[2].post("agent", "~~~text\nNEEDS_INPUT\nExample\n~~~");
    task.agents[3].post("agent", "Report\nNEEDS_INPUT\nCDESK_PUSH mock");
    let mut b = Board::default();
    b.projects.push(Project {
        name: "Test".into(),
        tasks: vec![task],
        ..Default::default()
    });
    ws.save_board(&b)?;
    let mut a = App::new(ws)?;
    assert_eq!(a.questions.len(), 1);
    assert!(a.live.is_empty());
    assert_eq!(a.b.agent().unwrap().status, State::Waiting);
    assert_eq!(a.b.agent().unwrap().history[0].text, report);
    let request = &a.questions[0].request;
    assert_eq!(request.prompt, "How should I create the new repository?");
    assert_eq!(
        request.options,
        ["Create locally", "I will create it", "Keep the plan"]
    );
    let view = render(&a, 100, 32);
    for label in [
        "[A] Create locally",
        "[B] I will create it",
        "[C] Keep the plan",
        "[O] Other",
    ] {
        assert!(view.contains(label), "{label}");
    }
    key(&mut a, K::Esc)?;
    a.save()?;
    let mut a = App::new(a.ws)?;
    assert!(a.questions.is_empty());
    key(&mut a, K::Enter)?;
    assert_eq!(a.questions[0].request.options.len(), 3);
    Ok(())
}

#[test]
#[cfg(feature = "fixtures")]
fn task_context_reaches_cli_once_per_public_change_across_restarts() -> Result<()> {
    let mut ws = Workspace::fixture()?;
    ws.fixture = false;
    let mut cfg = Settings::default();
    let p = &mut cfg.providers[0];
    p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
    *p = cdesk::engine::catalog(&ws.home, p)?;
    let mut task = Task::new("TEST-GOAL", Model::default());
    let file = ws.task_dir(&task.uid).join("context.json");
    task.approved.push(cdesk::secrets::key_id(p));
    task.agents[0].status = State::Done;
    task.agents[0].post("agent", "SHARED-FIRST");
    task.agents[0].post("you", "PRIVATE prompt");
    task.agents[0].notes.push("PRIVATE note".into());
    task.agents.push(Agent::new("Tester", Model::default()));
    task.selected = 1;
    let mut b = Board::default();
    b.projects.push(Project {
        name: "Test".into(),
        tasks: vec![task],
        ..Default::default()
    });
    save(&ws.settings_path(), &cfg)?;
    ws.save_board(&b)?;
    for expected in ["Initial context received", "No update", "Delta received"] {
        let mut a = App::new(ws)?;
        let delta = expected == "Delta received";
        if delta {
            a.b.task_mut().unwrap().agents[0].post("monitor", "SHARED-SECOND");
        }
        key(&mut a, K::Enter)?;
        a.insert("check-context");
        send(&mut a)?;
        wait(&mut a, |a| a.live.is_empty() || !a.questions.is_empty());
        assert!(a.questions.is_empty());
        let receiver = a.b.agent().unwrap();
        assert_eq!(receiver.history.last().unwrap().text, expected);
        assert!(!receiver.history.iter().any(|m| m.text.contains("SHARED-")));
        a.save()?;
        let snapshot = fs::read_to_string(&file)?;
        assert!(!snapshot.contains("PRIVATE"));
        assert_eq!(snapshot.contains("SHARED-FIRST"), !delta);
        assert_eq!(snapshot.contains("SHARED-SECOND"), delta);
        ws = a.ws;
    }
    Ok(())
}

#[test]
#[cfg(feature = "fixtures")]
fn provider_choice_to_agent_question_while_models_is_open() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = fixture()?;
    a.b = Board::default();
    a.ws.fixture = false;
    a.ws.root = temp.path().to_owned();
    let p = &mut a.cfg.providers[0];
    p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
    *p = cdesk::engine::catalog(&a.ws.home, p)?;
    ch(&mut a, 'n')?;
    a.insert("Evaluation");
    send(&mut a)?;
    ch(&mut a, 'm')?;
    wait(&mut a, |a| !a.questions.is_empty());
    let view = render(&a, 96, 32);
    for text in [
        "Allow Codex to lead this task?",
        "Model   mock",
        "Effort  High",
        "[Y] Yes",
    ] {
        assert!(view.contains(text), "{text}");
    }
    ch(&mut a, 'y')?;
    wait(&mut a, |a| !a.questions.is_empty() || a.live.is_empty());
    assert_eq!(a.questions.front().unwrap().request.options.len(), 4);
    assert!(render(&a, 96, 32).contains("[D] Overall project assessment"));
    ch(&mut a, 'd')?;
    wait(&mut a, |a| a.live.is_empty());
    assert!(a.questions.is_empty());
    assert_eq!(a.screen, Screen::Models);
    let agent = a.b.agent().unwrap();
    assert_eq!(agent.status, State::Done);
    assert!(
        agent
            .history
            .iter()
            .any(|m| m.role == "you" && m.text == "Overall project assessment")
    );
    key(&mut a, K::Esc)?;
    key(&mut a, K::Enter)?;
    a.insert("report-question");
    send(&mut a)?;
    wait(&mut a, |a| a.live.is_empty());
    assert_eq!(a.b.agent().unwrap().status, State::Waiting);
    let request = &a.questions[0].request;
    assert_eq!(request.prompt, "How should I create the new repository?");
    assert_eq!(request.options.len(), 3);
    let history = &a.b.agent().unwrap().history;
    assert!(history[history.len() - 2].text.ends_with("Build blocked"));
    assert!(!history.last().unwrap().text.contains("NEEDS_INPUT"));
    ch(&mut a, 'c')?;
    wait(&mut a, |a| a.live.is_empty());
    let agent = a.b.agent().unwrap();
    assert_eq!(agent.status, State::Done);
    assert_eq!(agent.history[agent.history.len() - 2].text, "Keep the plan");
    Ok(())
}
#[test]
fn dialog_scrolling_and_provider_metadata() -> Result<()> {
    let mut a = fixture()?;
    let agent = a.b.agent().unwrap().id.clone();
    a.questions.push_back(Choice {
        kind: Decision::Worker(agent.clone()),
        request: Request::approval("Allow Codex to handle Lead for this task?".into()),
    });
    let view = render(&a, 80, 24);
    for text in [
        "Approval requested",
        "Task    Prevent duplicate charges",
        "Agent   Theo",
        "Model   gpt-5.3-codex",
        "Effort  High",
        "[Y] Yes",
        "[N] No",
        "[O] Other",
    ] {
        assert!(view.contains(text), "{text}");
    }
    ch(&mut a, 'n')?;
    a.questions.push_back(Choice {
        kind: Decision::Reply(agent),
        request: Request::from_text(&format!("{}\n{QUESTION}", "long question ".repeat(140))),
    });
    assert!(render(&a, 52, 14).contains("Up / Down to scroll"));
    for _ in 0..60 {
        key(&mut a, K::PageDown)?;
    }
    assert!(render(&a, 52, 14).contains("[O] Other"));
    key(&mut a, K::Esc)?;
    Ok(())
}
#[test]
fn question_formats() {
    for text in [
        "* First\n* Second",
        "• First\n• Second",
        "1. First\n2. Second",
        "A) First\nB) Second",
        "(a) First\n(b) Second",
    ] {
        assert_eq!(Request::from_text(text).options, ["First", "Second"]);
    }
    assert!(Request::from_text("What repo?").options.is_empty());
    assert_eq!(Request::from_text("Should I run it?").key(1), Some('n'));
    let structured = Request::question(QUESTION.into(), vec!["Check".into(), "Stop".into()]);
    assert_eq!(structured.options, ["Check", "Stop"]);
}
#[test]
fn task_colors_and_agent_symbols_are_independent() -> Result<()> {
    let mut a = fixture()?;
    ch(&mut a, 'n')?;
    let view = render(&a, 80, 24);
    assert!(view.contains("Color  None") && !view.contains("F4  Clear"));
    key(&mut a, K::F(2))?;
    a.insert("New task");
    send(&mut a)?;
    assert_eq!(a.b.task().unwrap().color, 1);
    assert_eq!(
        a.b.template()
            .current()
            .unwrap()
            .tasks
            .last()
            .unwrap()
            .color,
        1
    );
    ch(&mut a, 'v')?;
    key(&mut a, K::End)?;
    for _ in 1..COLORS.len() {
        key(&mut a, K::Enter)?;
    }
    assert_eq!(a.b.task().unwrap().color, 0);
    key(&mut a, K::Esc)?;
    a.key(KeyEvent::new(K::F(2), M::SHIFT))?;
    key(&mut a, K::F(3))?;
    for _ in 0..COLORS.len() {
        key(&mut a, K::F(2))?;
    }
    key(&mut a, K::Enter)?;
    assert_eq!(a.b.agent().unwrap().color, 0);
    assert_eq!(a.b.agent().unwrap().symbol, "•");
    Ok(())
}
#[test]
#[cfg(feature = "fixtures")]
fn prepr_answers_followups_and_retries_only_missing_threads() -> Result<()> {
    for claude in [false, true] {
        let temp = tempfile::tempdir()?;
        let mut a = fixture()?;
        ch(&mut a, 'r')?;
        wait(&mut a, |a| a.screen == Screen::Review);
        let sid = a.rev.as_ref().unwrap().sid;
        a.ws.fixture = false;
        a.ws.root = temp.path().to_owned();
        let provider = &mut a.cfg.providers[0];
        provider.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
        provider.claude = claude;
        a.b.task_mut()
            .unwrap()
            .approved
            .push(cdesk::secrets::key_id(provider));
        a.cfg.routes[3] = Model {
            provider: 0,
            name: if claude { "claude-mock" } else { "mock" }.into(),
            effort: String::new(),
        };
        key(&mut a, K::Right)?;
        key(&mut a, K::Right)?;
        for text in ["Why keep the key?", "Check retries", "How many charges?"] {
            key(&mut a, K::Enter)?;
            a.insert(text);
            send(&mut a)?;
            key(&mut a, K::Down)?;
        }
        ch(&mut a, 'd')?;
        key(&mut a, K::Down)?;
        assert!(render(&a, 120, 28).contains("Queued #2"));
        assert!(render(&a, 120, 28).contains("Replying #"));
        wait(&mut a, |a| a.live.is_empty());
        let r = a.rev.as_ref().unwrap();
        assert_eq!(r.sid, sid);
        let view = render(&a, 120, 28);
        assert!(
            view.contains("Your turn #2") && view.contains("Which retry?"),
            "{view} {:?}",
            a.b.task().unwrap().agents.last().unwrap().history
        );
        assert!(r.threads.iter().all(|t| !t.closed && t.answered()));
        assert!(r.feedback().is_empty());
        assert_eq!(
            r.threads[2].replies[0].body,
            "The original key prevents duplicates."
        );
        ch(&mut a, 'a')?;
        a.insert("Review the timeout instead");
        send(&mut a)?;
        let text =
            &a.b.task()
                .unwrap()
                .agents
                .last()
                .unwrap()
                .history
                .last()
                .unwrap()
                .text;
        assert!(text.contains("Thread #2") && !text.contains("Thread #1"));
        wait(&mut a, |a| a.live.is_empty());
        let r = a.rev.as_ref().unwrap();
        let saved = Review::open(&r.source, &r.uid, sid)?;
        let t = &saved.threads[1];
        assert_eq!(
            t.replies.iter().map(|m| m.agent).collect::<Vec<_>>(),
            [true, false, true]
        );
        assert!(t.replies[2].body.contains("five seconds"));
        assert_eq!(saved.threads[0].replies.len(), 1);
        assert_eq!(saved.threads[2].replies.len(), 1);
        assert!(saved.feedback().is_empty() && !t.closed);
        assert!(a.questions.is_empty());
        ch(&mut a, 'x')?;
        assert!(a.rev.as_ref().unwrap().threads[1].closed);
    }
    Ok(())
}
#[test]
fn prepr_enter_opens_bottom_composer_and_replies_directly_on_the_code() -> Result<()> {
    use ratatui::style::Color;
    let mut a = fixture()?;
    ch(&mut a, 'r')?;
    wait(&mut a, |a| a.screen == Screen::Review);
    key(&mut a, K::Right)?;
    key(&mut a, K::Right)?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.composer().unwrap().kind, FormKind::Comment);
    for (w, h) in [(52u16, 14u16), (115, 31), (170, 45)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h))?;
        terminal.draw(|frame| ui::draw(frame, &a))?;
        let buf = terminal.backend().buffer();
        let x = (w / 4).clamp(18, 42) + 3;
        let y = h - 2 - a.composer_height(h);
        assert_eq!(buf[(x, y)].symbol(), ">");
        assert_eq!(buf[(x + 2, y)].bg, Color::Rgb(93, 248, 145));
    }
    a.insert("cancel this");
    key(&mut a, K::Esc)?;
    assert!(a.live.is_empty() && a.rev.as_ref().unwrap().threads.is_empty());
    key(&mut a, K::Enter)?;
    a.insert("Why this key?");
    a.key(KeyEvent::new(K::Enter, M::CONTROL | M::ALT))?;
    assert!(a.form.is_none() && a.live.len() == 1);
    wait(&mut a, |a| a.live.is_empty());
    for mode in ['1', '2', '3'] {
        ch(&mut a, mode)?;
        let view = render(&a, 160, 38);
        let code = view.find("cart.paymentKey").unwrap();
        let question = view.find("Why this key?").unwrap();
        let answer = view.find("The cart keeps").unwrap();
        let next = view.find("charge(cart.total, key)").unwrap();
        assert!(
            code < question && question < answer && answer < next,
            "{view}"
        );
    }
    key(&mut a, K::Enter)?;
    assert_eq!(a.composer().unwrap().kind, FormKind::Reply);
    a.insert("Add a missing key guard");
    a.key(KeyEvent::new(K::Enter, M::CONTROL | M::ALT))?;
    wait(&mut a, |a| a.live.is_empty() && a.background == 0);
    let r = a.rev.as_ref().unwrap();
    assert_eq!(r.threads.len(), 1);
    assert!(r.threads[0].closed && !r.files_focus);
    assert_eq!(r.threads[0].replies.len(), 3);
    assert!(render(&a, 160, 38).contains("Added a guard"));
    Ok(())
}
#[test]
fn inline_discussion_has_blank_rows_outside_and_contiguous_messages_inside() -> Result<()> {
    use ratatui::style::Color;
    let mut a = fixture()?;
    ch(&mut a, 'r')?;
    wait(&mut a, |a| a.screen == Screen::Review);
    let r = a.rev.as_mut().unwrap();
    r.comment(false, "First question")?;
    let conn = rusqlite::Connection::open(&r.source)?;
    for (agent, body) in [
        (true, "First answer\nMore detail"),
        (false, "Second question"),
        (true, "Second answer"),
    ] {
        conn.execute(
            "INSERT INTO replies(comment,agent,body) VALUES(?,?,?)",
            rusqlite::params![r.threads[0].id, agent, body],
        )?;
    }
    r.reload_threads()?;
    key(&mut a, K::Right)?;
    key(&mut a, K::Right)?;
    for mode in ['1', '2', '3'] {
        ch(&mut a, mode)?;
        let mut term = Terminal::new(TestBackend::new(150, 36))?;
        term.draw(|f| ui::draw(f, &a))?;
        let b = term.backend().buffer();
        let start = 150 / 4 + 2;
        let text = |y| (start..150).map(|x| b[(x, y)].symbol()).collect::<String>();
        let y = (0..36)
            .find(|&y| text(y).contains("First question"))
            .unwrap();
        let user = b[(start, y)].bg;
        let agent = b[(start, y + 1)].bg;
        assert_ne!(user, agent);
        assert!(text(y - 2).contains("cart.paymentKey"));
        for gap in [y - 1, y + 5] {
            assert!(text(gap).trim().is_empty());
            assert!((start..150).all(|x| b[(x, gap)].bg == Color::Rgb(5, 18, 14)));
        }
        for (dy, name, color) in [
            (0, "First question", user),
            (1, "First answer", agent),
            (2, "More detail", agent),
            (3, "Second question", user),
            (4, "Second answer", agent),
        ] {
            assert!(text(y + dy).contains(name));
            assert!((start..150).all(|x| b[(x, y + dy)].bg == color));
        }
        assert!(text(y + 6).contains("charge(cart.total, key)"));
    }
    // Tiny views prioritize reading the reply over decorative space.
    assert!(render(&a, 52, 14).contains("Second answer"));
    // Separate threads on the same line share one empty row.
    a.rev.as_mut().unwrap().comment(false, "Another topic")?;
    let mut term = Terminal::new(TestBackend::new(150, 36))?;
    term.draw(|f| ui::draw(f, &a))?;
    let b = term.backend().buffer();
    let text = |y| (39..150).map(|x| b[(x, y)].symbol()).collect::<String>();
    let y = (0..36)
        .find(|&y| text(y).contains("Another topic"))
        .unwrap();
    assert!(text(y - 1).trim().is_empty());
    assert!(text(y + 1).contains("Unsent"));
    assert!(text(y + 2).trim().is_empty());
    assert!(text(y + 3).contains("First question"));
    assert!(text(y + 8).trim().is_empty());
    assert!(text(y + 9).contains("charge(cart.total, key)"));
    Ok(())
}
#[test]
fn fixture_publish_closes_only_the_requested_fix_after_a_new_snapshot() -> Result<()> {
    let mut a = fixture()?;
    ch(&mut a, 'r')?;
    wait(&mut a, |a| a.screen == Screen::Review);
    let first = a.rev.as_ref().unwrap().sid;
    for msg in [
        "Why this key?",
        "Add a missing key guard",
        "What about this?",
        "Need details",
    ] {
        ch(&mut a, 'c')?;
        a.insert(msg);
        send(&mut a)?;
    }
    ch(&mut a, 'd')?;
    ch(&mut a, 'x')?;
    key(&mut a, K::Down)?;
    ch(&mut a, 'a')?;
    a.insert("Different question");
    send(&mut a)?;
    ch(&mut a, 'a')?;
    a.insert("Draft still in progress");
    wait(&mut a, |a| a.live.is_empty());
    assert_eq!(
        a.form.as_ref().unwrap().input.text,
        "Draft still in progress"
    );
    assert_eq!(a.rev.as_ref().unwrap().sid, first);
    key(&mut a, K::Esc)?;
    wait(&mut a, |a| a.rev.as_ref().unwrap().sid > first);
    assert_eq!(a.screen, Screen::Threads);
    let r = a.rev.as_ref().unwrap();
    let sid = r.sid;
    assert!(r.doc.new.text.contains("Missing payment key"));
    assert!(r.threads[0].closed && r.threads[0].replies.is_empty());
    assert!(r.threads[1].answered() && r.threads[1].replies[0].body == "Different question");
    assert!(r.threads[2].closed && r.threads[2].answered());
    assert!(!r.threads[3].closed && r.threads[3].answered());
    assert!(!r.feedback().contains("Why this key?"));
    key(&mut a, K::Esc)?;
    ch(&mut a, 'R')?;
    wait(&mut a, |a| a.background == 0);
    assert_eq!(a.rev.as_ref().unwrap().sid, sid);
    Ok(())
}
#[test]
fn layout_rendering_and_comments() -> Result<()> {
    let mut a = fixture()?;
    ch(&mut a, 'r')?;
    wait(&mut a, |a| a.screen == Screen::Review);
    assert_eq!(a.rev.as_ref().unwrap().visible.len(), 3);
    ch(&mut a, 't')?;
    assert_eq!(a.rev.as_ref().unwrap().visible.len(), 5);
    key(&mut a, K::Down)?;
    ch(&mut a, 't')?;
    assert_eq!(a.rev.as_ref().unwrap().index(), Some(2));
    ch(&mut a, 'c')?;
    a.insert("Check idempotency");
    send(&mut a)?;
    for k in ['1', '2', '3'] {
        ch(&mut a, k)?;
        for w in [52, 80, 148, 194] {
            assert!(render(&a, w, 23).contains("Files"));
        }
    }
    ch(&mut a, 'd')?;
    ch(&mut a, 'a')?;
    a.insert("Also retry");
    send(&mut a)?;
    key(&mut a, K::Esc)?;
    let view = render(&a, 130, 32);
    assert!(
        view.contains("Also retry") && view.contains("Queued"),
        "{view}"
    );
    assert_eq!(a.screen, Screen::Review);
    assert!(a.b.task().unwrap().agents.last().unwrap().reviewer);
    ch(&mut a, 'A')?;
    assert!(a.b.agent().unwrap().reviewer);
    a.key(KeyEvent::new(K::Char('r'), M::ALT))?;
    assert_eq!(a.screen, Screen::Review);
    for tx in a.live.values() {
        let _ = tx.send(cdesk::engine::Control::Stop);
    }
    Ok(())
}
#[test]
fn connections_show_relevant_actions_at_every_terminal_size() -> Result<()> {
    let mut a = fixture()?;
    a.ws.fixture = false;
    for k in [K::Esc, K::Down, K::Enter] {
        key(&mut a, k)?;
    }
    assert_eq!(a.screen, Screen::Connections);
    a.cfg.providers[0].cli = format!("C:/{}codex.exe", "folder/".repeat(30));
    a.cfg.providers[2].reset_catalog();
    for (i, provider) in ["Codex", "Claude Code", "OpenAI", "Anthropic"]
        .iter()
        .enumerate()
    {
        if i > 0 {
            key(&mut a, K::Down)?;
        }
        let api = i >= 2;
        for (w, h) in [(52, 14), (60, 16), (80, 24), (156, 46)] {
            let view = render(&a, w, h);
            let panel = view
                .chars()
                .collect::<Vec<_>>()
                .chunks(w as usize)
                .skip(6)
                .map(|line| {
                    line[(w / 3).clamp(20, 36) as usize + 3..]
                        .iter()
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join("\n");
            let toggle = if a.cfg.providers[i].auto {
                "Disable for harness"
            } else {
                "Enable for harness"
            };
            for action in [*provider, "Refresh models", toggle, "Edit CLI path"] {
                assert!(panel.contains(action), "{w}x{h} {action}\n{panel}");
            }
            assert!(!view.contains("Auto"));
            assert!(view.contains("Enabled"));
            assert!(view.contains("Add API"));
            assert!(!view.contains("settings.json"));
            assert_eq!(panel.contains("Set up or sign in"), !api);
            assert_eq!(panel.contains("Save API key"), api);
            assert_eq!(panel.contains("Edit API URL"), api);
            if h >= 24 {
                let count = a.cfg.providers[i].models.len();
                if count == 0 {
                    assert!(panel.contains("Not loaded"));
                } else {
                    assert!(panel.contains(&format!("{count}/{count} selected")));
                    assert!(panel.contains(&a.cfg.providers[i].models[0]));
                }
                if api {
                    assert!(panel.contains(&a.cfg.providers[i].url));
                    assert!(panel.contains(&a.cfg.providers[i].key_env));
                } else if i == 0 {
                    assert!(panel.contains("codex.exe"));
                }
            }
        }
    }
    Ok(())
}

#[test]
fn connection_shortcuts_match_the_active_provider() -> Result<()> {
    let mut a = fixture()?;
    a.screen = Screen::Connections;
    assert!(!render(&a, 90, 24).contains("Set up or sign in"));
    let enabled = render(&a, 80, 24);
    assert!(enabled.contains("Harness   Enabled   cdesk can choose this provider"));
    assert!(enabled.contains("Disable for harness"));
    ch(&mut a, 'a')?;
    assert!(!a.cfg.providers[0].auto);
    let disabled = render(&a, 80, 24);
    assert!(disabled.contains("Harness   Disabled  Overrides and PrePR still work"));
    assert!(disabled.contains("Enable for harness"));
    assert!(!disabled.contains("Enabled"));
    ch(&mut a, 'u')?;
    assert!(a.form.is_none());
    key(&mut a, K::Down)?;
    key(&mut a, K::Down)?;
    for (k, kind) in [
        ('k', FormKind::ApiKey),
        ('e', FormKind::Cli),
        ('u', FormKind::Url),
        ('n', FormKind::NewProvider),
    ] {
        ch(&mut a, k)?;
        assert_eq!(a.form.as_ref().unwrap().kind, kind);
        key(&mut a, K::Esc)?;
    }
    ch(&mut a, 'r')?;
    assert!(a.message.contains("sample models"));
    Ok(())
}

#[test]
fn subscription_letters_accept_caps_lock_and_shift_without_affecting_editors() -> Result<()> {
    let mut a = fixture()?;
    for k in [K::Esc, K::Down, K::Enter] {
        key(&mut a, k)?;
    }
    assert_eq!(a.screen, Screen::Connections);
    for mods in [M::NONE, M::SHIFT] {
        let press = |a: &mut App, c: char| {
            let c = if mods == M::SHIFT {
                c.to_ascii_lowercase()
            } else {
                c
            };
            a.key(KeyEvent::new(K::Char(c), mods))
        };
        for i in [0, 1, 2, 3] {
            a.menu = i;
            let before = a.cfg.providers[i].auto;
            press(&mut a, 'A')?;
            assert_ne!(a.cfg.providers[i].auto, before);
            press(&mut a, 'R')?;
            assert!(a.message.contains("sample models"));
            for (c, kind) in [
                ('E', FormKind::Cli),
                ('N', FormKind::NewProvider),
                ('K', FormKind::ApiKey),
                ('U', FormKind::Url),
            ] {
                if i < 2 && matches!(c, 'K' | 'U') {
                    continue;
                }
                press(&mut a, c)?;
                assert_eq!(a.form.as_ref().unwrap().kind, kind);
                if c == 'N' {
                    for ch in "ArEkUN".chars() {
                        key(&mut a, K::Char(ch))?;
                    }
                    assert_eq!(a.form.as_ref().unwrap().input.text, "ArEkUN");
                }
                key(&mut a, K::Esc)?;
                assert_eq!(a.menu, i);
            }
        }
    }
    Ok(())
}

#[test]
fn narrow_layouts_and_paste() -> Result<()> {
    let mut a = fixture()?;
    for screen in [
        Screen::Home,
        Screen::Menu,
        Screen::Settings,
        Screen::Actions,
        Screen::Models,
        Screen::Picker,
        Screen::Connections,
        Screen::Spaces,
        Screen::Help,
        Screen::Keys,
    ] {
        a.screen = screen;
        for (w, h) in [(36, 10), (52, 14), (80, 24), (160, 54)] {
            let _ = render(&a, w, h);
        }
    }
    a.screen = Screen::Home;
    ch(&mut a, 'n')?;
    a.insert("é 🚀 漢字\nline");
    key(&mut a, K::Up)?;
    key(&mut a, K::Backspace)?;
    assert!(render(&a, 85, 24).contains("> "));
    Ok(())
}
#[test]
fn snapshot_persistence_and_carry() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("data.sqlite");
    let mut files = capture::sample();
    let id = publish(&path, "abc", &files)?;
    assert_eq!(id, publish(&path, "abc", &files)?);
    let mut r = Review::open(&path, "abc", id)?;
    r.comment(false, "change line")?;
    r.viewed()?;
    r.choose(1)?;
    r.viewed()?;
    files[2].new = capture::Content::new(b"replacement\n".to_vec());
    let id2 = publish(&path, "abc", &files)?;
    assert_ne!(id, id2);
    let next = Review::open(&path, "abc", id2)?;
    assert!(next.files[0].viewed);
    assert!(!next.files[2].viewed);
    assert_eq!(next.threads[0].line, 61);
    assert_eq!(next.threads[0].sid, id2);
    assert_eq!(next.files[0].comments, 1);
    assert!(next.feedback().contains("change line"));
    assert!(Review::open(&path, "wrong", id).is_err());
    Ok(())
}
#[test]
fn expansion_and_modes() {
    let changes = capture::sample();
    let item = &changes[0];
    let mut d = Doc::new(
        item.old.text.to_string(),
        item.new.text.to_string(),
        String::new(),
        0,
        false,
    );
    assert_eq!(d.anchor(), ("new", 61));
    let n = d.rows.len();
    d.page(0, -1);
    assert_eq!(d.anchor(), ("new", 41));
    assert_eq!(d.rows.len(), n + 20);
    d.change_mode(1);
    assert_eq!(d.anchor(), ("new", 41));
    d.change_mode(2);
    assert!(
        d.rows
            .iter()
            .all(|r| matches!(r,Row::Code(_,s) if s.new!=0))
    );
    d.page(2, 1);
    assert_eq!(d.anchor(), ("new", 61));
    let mut e = Doc::new("a\nb\n".into(), String::new(), String::new(), 2, true);
    e.step(1);
    assert_eq!(e.anchor(), ("old", 2));
}
#[test]
fn launch_folder_persists_its_own_board() -> Result<()> {
    use std::{env, path::PathBuf, process::Command};
    // Isolate the process working directory and private storage from other tests.
    if env::var_os("CDESK_FOLDER_TEST").is_none() {
        let temp = tempfile::tempdir()?;
        let launch = temp.path().join("repos with spaces");
        fs::create_dir(&launch)?;
        let result = Command::new(env::current_exe()?)
            .args([
                "--exact",
                "launch_folder_persists_its_own_board",
                "--nocapture",
            ])
            .env("CDESK_FOLDER_TEST", "1")
            .env("CDESK_HOME", temp.path().join("state"))
            .current_dir(launch)
            .status()?;
        assert!(result.success());
        return Ok(());
    }
    let root = fs::canonicalize(".")?;
    let home = home()?;
    let other = root.join("other");
    fs::create_dir_all(&home)?;
    fs::create_dir(&other)?;
    let local = root.join(".cdesk-rust");
    let layout = local.join("workspace.json");
    let open = |path| App::new(Workspace::open(path)?);
    drop(fixture()?);
    assert!(open(Some(PathBuf::new())).is_err());
    assert!(open(Some(root.join("missing"))).is_err());
    assert!(!local.exists());
    {
        let mut app = open(None)?;
        assert_eq!(app.screen, Screen::Setup);
        assert!(!app.cfg.setup_complete);
        key(&mut app, K::Esc)?;
        assert_eq!(app.screen, Screen::Home);
        assert!(!app.ws.settings_path().exists());
        assert_eq!(app.ws.root, root);
        assert!(layout.is_file() && !other.join(".cdesk-rust").exists());
        assert_eq!(fs::read_to_string(local.join(".gitignore"))?.trim(), "*");
        assert!(open(Some(root.clone())).is_err());
        app.b.projects.push(Project {
            name: "Launch project".into(),
            tasks: vec![Task::new("private task description", Model::default())],
            ..Default::default()
        });
        app.save()?;
        let summary: serde_json::Value = read(&layout)?;
        assert_eq!(summary["projects"][0]["name"], "Launch project");
        assert!(!summary.to_string().contains("private task description"));
        assert!(!local.join("board.json").exists());
    }
    let mut second = open(Some(other.clone()))?;
    assert!(second.b.projects.is_empty());
    assert!(other.join(".cdesk-rust/workspace.json").is_file());
    assert_eq!(second.screen, Screen::Setup);
    #[cfg(feature = "fixtures")]
    {
        let cli = env!("CARGO_BIN_EXE_cdesk-fixture");
        key(&mut second, K::Home)?;
        key(&mut second, K::Down)?;
        second.setup.as_mut().unwrap().choices[1].edit(cli)?;
        key(&mut second, K::Enter)?;
        wait(&mut second, |app| app.background == 0);
        assert!(render(&second, 80, 20).contains("Signed in"));
        key(&mut second, K::Enter)?;
        assert_eq!(second.screen, Screen::Home);
        assert!(home.join("settings.json").is_file());
        assert!(!local.join("settings.json").exists());
        assert!(!other.join(".cdesk-rust/settings.json").exists());
    }
    #[cfg(not(feature = "fixtures"))]
    key(&mut second, K::Esc)?;
    let restored = open(None)?;
    #[cfg(feature = "fixtures")]
    {
        assert_eq!(restored.screen, Screen::Home);
        assert!(restored.cfg.setup_complete);
        assert!(restored.cfg.routes.iter().all(|m| m.provider == 1));
        assert!(restored.cfg.providers[1].auto && !restored.cfg.providers[0].auto);
        assert_eq!(restored.cfg.providers[1].preferred_model, "claude-mock");
    }
    assert_eq!(restored.b.task().unwrap().title, "private task description");
    assert!(!home.join("default").exists());
    Ok(())
}
#[test]
fn discovery_stays_inside_the_workspace_and_skips_private_storage() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = temp.path().join("workspace");
    let home = root.join("state");
    for repo in [
        root.join("local"),
        home.join("worktree"),
        temp.path().join("repos/sibling"),
    ] {
        fs::create_dir_all(repo.join(".git"))?;
    }
    let found = vcs::discover(&root, &home);
    assert_eq!(found.len(), 1);
    assert!(found.contains_key("local"));
    assert!(vcs::discover(&root.join("missing"), &home).is_empty());
    Ok(())
}
#[test]
fn workspace_menu_only_offers_templates() -> Result<()> {
    let mut a = fixture()?;
    let count = a.b.projects.len();
    for k in [K::Esc, K::Down, K::Down, K::Down, K::Enter] {
        key(&mut a, k)?;
    }
    assert_eq!(a.screen, Screen::Spaces);
    let view = render(&a, 108, 28);
    assert!(!view.contains("Open workspace folder"));
    assert!(!view.contains("Default workspace"));
    assert_eq!(cdesk::app::SPACES.len(), 2);
    assert!(view.contains("> Save as template"));
    key(&mut a, K::Enter)?;
    assert_eq!(a.form.as_ref().unwrap().kind, FormKind::Template);
    a.insert("sample");
    send(&mut a)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.form.as_ref().unwrap().kind, FormKind::UseTemplate);
    a.insert("sample");
    send(&mut a)?;
    assert_eq!(a.screen, Screen::Home);
    assert_eq!(a.b.projects.len(), count * 2);
    Ok(())
}
#[test]
fn templates_and_recovery() -> Result<()> {
    let mut b = Board::fixture();
    b.agent_mut().unwrap().notes.push("private note".into());
    let t = b.template();
    assert_ne!(b.task().unwrap().uid, t.task().unwrap().uid);
    assert!(t.agent().unwrap().history.is_empty() && t.agent().unwrap().notes.is_empty());
    b.recover()?;
    assert!(
        !b.projects
            .iter()
            .flat_map(|p| &p.tasks)
            .any(|t| t.running())
    );
    Ok(())
}
#[test]
fn import_is_disposable() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("old.sqlite");
    let c = rusqlite::Connection::open(&path)?;
    c.execute_batch("CREATE TABLE snapshots(id INTEGER PRIMARY KEY,payload TEXT NOT NULL)")?;
    let value = serde_json::json!({"repos":[{"name":"sample","files":[{"path":"app.rs","status":"M","old":"example","new":"change","blocks":[]}]}],"title":"Test"});
    c.execute("INSERT INTO snapshots VALUES (8,?)", [value.to_string()])?;
    drop(c);
    let before = fs::read(&path)?;
    let mut app = fixture()?;
    preview::load(&mut app, &path, 8)?;
    app.rev.as_mut().unwrap().comment(false, "disposable")?;
    assert_eq!(fs::read(&path)?, before);
    Ok(())
}
fn test_repos(root: &std::path::Path, dir: &std::path::Path) -> Result<Vec<vcs::Repo>> {
    fs::create_dir_all(dir)?;
    let mut sources = vec![];
    for name in ["api", "web client"] {
        let p = root.join(name);
        fs::create_dir(&p)?;
        vcs::git(&p, &["init", "-b", "main"])?;
        fs::write(p.join("hello.txt"), "old\n")?;
        fs::write(p.join("deleted.txt"), "deleted\n")?;
        vcs::git(&p, &["add", "."])?;
        vcs::git(
            &p,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=t@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "-c",
                "core.hooksPath=disabled",
                "commit",
                "-m",
                "base",
            ],
        )?;
        sources.push(name.to_string())
    }
    let catalog = vcs::discover(root, dir);
    assert_eq!(catalog.len(), 2);
    assert!(vcs::attach(dir, &catalog, &["../escape".into()]).is_err());
    assert_eq!(vcs::attach(dir, &catalog, &sources)?, sources);
    assert_eq!(vcs::attach(dir, &catalog, &sources)?, sources);
    vcs::manifest(dir)
}
#[test]
fn prepr_refresh_moves_inline_notes_then_marks_them_outdated() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = fixture()?;
    a.ws.fixture = false;
    let task = a.b.task_mut().unwrap();
    for agent in &mut task.agents {
        agent.status = State::Done;
    }
    let uid = task.uid.clone();
    let repos = test_repos(temp.path(), &a.ws.task_dir(&uid))?;
    let path = repos[0].path.join("hello.txt");
    fs::write(&path, "check_payment()\n")?;
    ch(&mut a, 'r')?;
    wait(&mut a, |a| a.background == 0);
    // Seed an unsent legacy note directly, without launching an external reviewer.
    a.rev.as_mut().unwrap().comment(false, "Verify retries")?;
    fs::write(&path, "prepare()\ncheck_payment()\n")?;
    ch(&mut a, 'R')?;
    wait(&mut a, |a| a.background == 0);
    assert_eq!(a.rev.as_ref().unwrap().doc.anchor(), ("new", 2));
    ch(&mut a, 'd')?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.rev.as_ref().unwrap().doc.anchor(), ("new", 2));
    assert!(render(&a, 120, 26).contains("Verify retries"));
    ch(&mut a, 'F')?;
    let draft = &a.form.as_ref().unwrap().input.text;
    assert!(draft.contains("new 2") && draft.contains("Verify retries"));
    key(&mut a, K::Esc)?;
    fs::write(&path, "old\n")?; // The last changed file disappears from the diff.
    ch(&mut a, 'R')?;
    wait(&mut a, |a| a.background == 0);
    assert!(a.rev.as_ref().unwrap().files.is_empty(), "{}", a.message);
    assert!(render(&a, 120, 26).contains("1 outdated"));
    ch(&mut a, 'd')?;
    let view = render(&a, 120, 26);
    for label in ["Outdated", "Verify retries", "check_payment()"] {
        assert!(view.contains(label), "{label}");
    }
    assert!(a.rev.as_ref().unwrap().feedback().is_empty());
    ch(&mut a, 'x')?;
    assert!(render(&a, 120, 26).contains("Done #"));
    Ok(())
}
#[test]
fn prepr_freezes_two_worktrees_while_an_agent_keeps_working() -> Result<()> {
    use cdesk::engine::Control;
    let temp = tempfile::tempdir()?;
    let mut a = fixture()?;
    a.ws.fixture = false;
    let mut task = Task::new("Live review", Model::default());
    let uid = task.uid.clone();
    let id = task.agents[0].id.clone();
    task.agents[0].status = State::Running;
    let (tx, rx) = std::sync::mpsc::channel();
    a.live.insert(id.clone(), tx);
    a.b = Board {
        projects: vec![Project {
            tasks: vec![task],
            ..Default::default()
        }],
        ..Default::default()
    };
    // Even before the agent attaches a repo, the user can open PrePR and
    // steer the running agent while the capture is pending.
    ch(&mut a, 'r')?;
    key(&mut a, K::Enter)?;
    a.insert("keep going");
    send(&mut a)?;
    assert!(matches!(rx.try_recv(), Ok(Control::Steer(m)) if m.text == "keep going"));
    wait(&mut a, |a| a.background == 0);
    assert_eq!(a.screen, Screen::Review, "{}", a.message);
    assert!(render(&a, 108, 28).contains("No changes yet. Shift+R"));
    let repos = test_repos(temp.path(), &a.ws.task_dir(&uid))?;
    for r in &repos {
        fs::write(r.path.join("hello.txt"), "first edit\n")?;
    }
    ch(&mut a, 'R')?;
    wait(&mut a, |a| a.background == 0);
    let r = a.rev.as_ref().unwrap();
    assert_eq!(r.files.len(), 2, "{}", a.message);
    let sid = r.sid;
    assert!(a.b.task().unwrap().dirty);
    assert!(render(&a, 108, 28).contains("Shift+R  Refresh"));
    for repo in &repos {
        fs::write(repo.path.join("hello.txt"), "later edit\n")?;
    }
    // Navigate to a file first loaded after the edits, then reopen from disk.
    ch(&mut a, ']')?;
    assert_eq!(a.rev.as_ref().unwrap().doc.new.text, "first edit\n");
    a.key(KeyEvent::new(K::Char('b'), M::ALT))?;
    a.rev = None;
    a.key(KeyEvent::new(K::Char('r'), M::ALT))?;
    wait(&mut a, |a| a.background == 0);
    assert_eq!(a.rev.as_ref().unwrap().sid, sid);
    assert_eq!(a.rev.as_ref().unwrap().doc.new.text, "first edit\n");
    assert!(a.live.contains_key(&id) && rx.try_recv().is_err());
    ch(&mut a, 'R')?;
    // Finishing mid-capture cannot certify that the snapshot caught the last edit.
    a.live.remove(&id);
    a.b.agent_mut().unwrap().status = State::Done;
    wait(&mut a, |a| a.background == 0);
    let refreshed = a.rev.as_ref().unwrap();
    assert_ne!(refreshed.sid, sid);
    assert_eq!(refreshed.doc.new.text, "later edit\n");
    assert!(a.b.task().unwrap().dirty);
    assert_eq!(
        Review::open(&a.ws.db(), &uid, sid)?.doc.new.text,
        "first edit\n"
    );
    ch(&mut a, 'R')?;
    wait(&mut a, |a| a.background == 0);
    assert!(!a.b.task().unwrap().dirty);
    Ok(())
}
#[test]
fn fixture_agent_continues_monitoring_during_prepr() -> Result<()> {
    let mut a = fixture()?;
    ch(&mut a, 'n')?;
    a.insert("monitor");
    send(&mut a)?;
    assert!(!a.live.is_empty());
    ch(&mut a, 'r')?;
    wait(&mut a, |a| a.background == 0);
    assert_eq!(a.screen, Screen::Review);
    let sid = a.rev.as_ref().unwrap().sid;
    wait(&mut a, |a| a.live.is_empty());
    assert_eq!(a.screen, Screen::Review);
    assert_eq!(a.rev.as_ref().unwrap().sid, sid);
    let task = a.b.task().unwrap();
    assert!(
        !task.agents[0]
            .history
            .iter()
            .any(|m| m.text.contains("Reading 4"))
    );
    let monitor = &task.agents[1];
    assert_eq!(monitor.specialty, Some(Specialty::Monitor));
    let logs = monitor
        .history
        .iter()
        .filter(|m| m.role == "monitor")
        .collect::<Vec<_>>();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].text.lines().count(), 4);
    assert!(logs[0].text.contains("Reading 4"));
    Ok(())
}
#[test]
fn disposable_git_worktrees() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join(id());
    let repos = test_repos(temp.path(), &dir)?;
    assert_eq!(repos.len(), 2);
    for r in &repos {
        fs::write(r.path.join("hello.txt"), "new\n")?;
        fs::write(r.path.join("binary.bin"), b"\0exe")?;
        fs::remove_file(r.path.join("deleted.txt"))?;
        assert_eq!(fs::read_to_string(r.origin.join("hello.txt"))?, "old\n");
    }
    let changes = capture::capture(&repos)?;
    assert_eq!(changes.len(), 6);
    assert!(changes.iter().any(|f| f.note() == "Binary file"));
    assert!(vcs::remove_clean(&dir).is_err());
    assert!(vcs::Push::prepare(&dir, "api").is_err());
    Ok(())
}
#[test]
fn reopen_restores_saved_branches_and_preserves_other_checkouts() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let mut a = fixture()?;
    // Use the real Git path with the fixture's private temporary workspace.
    a.ws.fixture = false;
    a.b.show_history = true;
    let dir = a.ws.task_dir(&a.b.task().unwrap().uid);
    let repos = test_repos(temp.path(), &dir)?;
    let api = &repos[0];
    let web = &repos[1];
    fs::write(api.path.join("hello.txt"), "saved on task branch\n")?;
    vcs::git(
        &api.path,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=disabled",
            "commit",
            "-am",
            "task change",
        ],
    )?;
    let head = vcs::git(&api.path, &["rev-parse", "HEAD"])?;
    assert_ne!(head, api.base);
    a.b.task_mut().unwrap().finish(false);
    ch(&mut a, 'v')?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    ch(&mut a, 'y')?;
    wait(&mut a, |a| a.background == 0);
    assert!(repos.iter().all(|r| !r.path.exists()), "{}", a.message);

    // A missing branch in the second repo must keep the task closed and retryable.
    vcs::git(&web.origin, &["branch", "-m", &web.branch, "moved"])?;
    ch(&mut a, 'v')?;
    key(&mut a, K::Enter)?;
    assert!(a.b.task().unwrap().completed);
    wait(&mut a, |a| a.background == 0);
    assert!(
        a.b.task().unwrap().completed && a.message.contains("web client"),
        "{}",
        a.message
    );
    assert!(repos.iter().all(|r| !r.path.exists()));
    vcs::git(&web.origin, &["branch", "-m", "moved", &web.branch])?;
    ch(&mut a, 'v')?;
    key(&mut a, K::Enter)?;
    ch(&mut a, '2')?;
    wait(&mut a, |a| a.background == 0);
    assert_eq!(a.b.tab, 1);
    assert!(!a.b.projects[0].tasks[0].finished(), "{}", a.message);
    assert!(a.live.is_empty());
    for repo in &repos {
        vcs::verify(repo)?;
    }
    assert_eq!(vcs::git(&api.path, &["rev-parse", "HEAD"])?, head);
    a.save()?;
    assert!(!a.ws.board()?.projects[0].tasks[0].finished());

    // Reopening a cancelled task after partial cleanup preserves dirty files.
    ch(&mut a, '1')?;
    fs::write(api.path.join("hello.txt"), "local edit")?;
    vcs::git(
        &web.origin,
        &["worktree", "remove", &web.path.to_string_lossy()],
    )?;
    a.b.task_mut().unwrap().finish(true);
    ch(&mut a, 'v')?;
    key(&mut a, K::Enter)?;
    wait(&mut a, |a| a.background == 0);
    assert!(
        !a.b.task().unwrap().finished() && a.message.contains("Restored 1 worktree"),
        "{}",
        a.message
    );
    vcs::verify(web)?;
    assert_eq!(
        fs::read_to_string(api.path.join("hello.txt"))?,
        "local edit"
    );
    assert_eq!(vcs::restore_missing(&dir)?, 0);
    assert_eq!(vcs::restore_missing(&temp.path().join("no-repos"))?, 0);
    Ok(())
}
#[cfg(windows)]
#[test]
fn api_key_encryption() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let provider = Settings::default().providers[2].clone();
    let fake = "temporary fixture credential";
    cdesk::secrets::store(temp.path(), &provider, fake)?;
    assert_eq!(cdesk::secrets::load(temp.path(), &provider)?, fake);
    for file in temp.path().read_dir()? {
        assert!(!fs::read_to_string(file?.path())?.contains(fake))
    }
    Ok(())
}
#[test]
fn remap_prepr_and_switch_without_reopening() -> Result<()> {
    let mut app = fixture()?;
    key(&mut app, K::Esc)?;
    for _ in 0..3 {
        key(&mut app, K::Enter)?
    }
    key(&mut app, K::Esc)?;
    key(&mut app, K::Tab)?;
    key(&mut app, K::Enter)?;
    ch(&mut app, 'b')?;
    assert_eq!(app.cfg.review_keys["Toggle tests"], "b");
    while app.screen != Screen::Home {
        key(&mut app, K::Esc)?
    }
    ch(&mut app, 'r')?;
    wait(&mut app, |a| a.screen == Screen::Review);
    ch(&mut app, 'b')?;
    assert_eq!(app.rev.as_ref().unwrap().visible.len(), 5);
    key(&mut app, K::Down)?;
    app.key(KeyEvent::new(K::Char('b'), M::ALT))?;
    assert_eq!(app.screen, Screen::Home);
    app.key(KeyEvent::new(K::Char('r'), M::ALT))?;
    assert_eq!(app.rev.as_ref().unwrap().index(), Some(1));
    Ok(())
}
#[test]
fn context_tools_effort_and_reset() -> Result<()> {
    let p = Provider {
        cli: std::env::current_exe()?.to_string_lossy().into(),
        ..Default::default()
    };
    let m = Model {
        name: "mock".into(),
        effort: "high".into(),
        ..Default::default()
    };
    let temp = tempfile::tempdir()?;
    let check = |p: &Provider| cdesk::engine::unavailable(p, &m, temp.path(), 12000, 100);
    assert!(check(&p).is_none());
    let mut a = p.clone();
    a.contexts.insert("mock".into(), 2000);
    assert!(check(&a).is_some());
    let mut a = p.clone();
    a.efforts.insert("mock".into(), vec!["low".into()]);
    assert!(check(&a).is_some());
    let mut a = p.clone();
    a.tools.insert("mock".into(), false);
    assert!(check(&a).is_some());
    let mut a = p;
    a.limited_until = 200;
    assert!(check(&a).is_some());
    a.limited_until = 99;
    assert!(check(&a).is_none());
    Ok(())
}
#[test]
fn fixture_capture_does_not_steal_a_draft() -> Result<()> {
    let mut a = fixture()?;
    ch(&mut a, 'r')?;
    ch(&mut a, 'n')?;
    a.insert("unsubmitted");
    wait(&mut a, |a| a.background == 0);
    assert_eq!(a.screen, Screen::Home);
    assert_eq!(a.form.as_ref().unwrap().input.text, "unsubmitted");
    assert!(a.b.task().unwrap().snapshot.is_some());
    Ok(())
}
