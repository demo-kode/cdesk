use anyhow::Result;
use cdesk::{
    app::{App, ModelTarget, Screen},
    data::*,
    ui,
};
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend};

fn key(a: &mut App, code: K) -> Result<()> {
    a.key(KeyEvent::new(code, KeyModifiers::NONE))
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

#[test]
fn helper_budget_defaults_and_settings_persist() -> Result<()> {
    let old: Settings = serde_json::from_str("{}")?;
    assert_eq!(old.max_helpers, 3);
    let mut a = App::new(Workspace::fixture()?)?;
    a.ws.fixture = false;
    key(&mut a, K::Esc)?;
    key(&mut a, K::Enter)?;
    key(&mut a, K::End)?;
    assert_eq!(a.settings_items()[a.menu], "Harness subtasks");
    assert!(view(&a, 98, 24).contains("Max automatic subtasks    3"));
    for _ in 0..5 {
        key(&mut a, K::Left)?;
    }
    assert_eq!(a.cfg.max_helpers, 0);
    assert!(view(&a, 98, 24).contains("Automatic subtasks    Off"));
    for _ in 0..10 {
        key(&mut a, K::Right)?;
    }
    assert_eq!(a.cfg.max_helpers, MAX_HELPERS);
    key(&mut a, K::Left)?;
    a.save()?;
    assert_eq!(a.ws.settings()?.max_helpers, MAX_HELPERS - 1);
    Ok(())
}

#[cfg(feature = "fixtures")]
mod delegation {
    use super::*;
    use std::time::{Duration, Instant};

    fn fixture() -> Result<App> {
        let mut a = App::new(Workspace::fixture()?)?;
        a.ws.fixture = false;
        a.cfg = Settings::default();
        let p = &mut a.cfg.providers[0];
        p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
        let mut task = Task::new("Harness", Model::default());
        task.approved.push(cdesk::secrets::key_id(p));
        task.agents.push(Agent::new("Manual", Model::default()));
        a.b = Board {
            projects: vec![Project {
                name: "Test".into(),
                tasks: vec![task],
                ..Default::default()
            }],
            ..Default::default()
        };
        for (i, route) in a.cfg.routes.iter_mut().enumerate() {
            route.name = format!("{}-model", ROLES[i].to_lowercase());
            route.effort = if i == 4 { "low" } else { "high" }.into();
        }
        Ok(a)
    }
    fn send(a: &mut App, prompt: &str) -> Result<()> {
        key(a, K::Enter)?;
        a.insert(prompt);
        a.key(KeyEvent::new(K::Enter, KeyModifiers::ALT))
    }
    fn wait(a: &mut App) {
        let start = Instant::now();
        while !a.live.is_empty() && a.questions.is_empty() {
            a.drain();
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "{:?}",
                a.b.task().unwrap().agents
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    fn until_retry(a: &mut App, label: &str) {
        let start = Instant::now();
        while !a.b.agent().unwrap().connection.starts_with(label) {
            a.drain();
            assert!(!a.live.is_empty() && start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(view(a, 120, 32).contains(label));
        assert!(a.questions.is_empty());
    }

    #[test]
    fn live_weekly_allowance_is_shared_on_the_same_connection_only() -> Result<()> {
        for claude in [false, true] {
            let mut a = fixture()?;
            a.cfg.providers[0].claude = claude;
            a.b.task_mut().unwrap().approved = vec![cdesk::secrets::key_id(&a.cfg.providers[0])];
            send(&mut a, "weekly quota")?;
            wait(&mut a);
            let expected = if claude { 37 } else { 42 };
            assert_eq!(a.weekly_percent(), Some(expected));
            key(&mut a, K::Down)?;
            assert_eq!(a.weekly_percent(), Some(expected));
            a.b.agent_mut().unwrap().model.provider = 1;
            assert_eq!(a.weekly_percent(), None);
        }
        Ok(())
    }
    #[test]
    fn native_reconnect_is_visible_without_an_extra_turn() -> Result<()> {
        let mut a = fixture()?;
        send(&mut a, "native retry")?;
        until_retry(&mut a, "Reconnecting");
        wait(&mut a);
        let agent = a.b.agent().unwrap();
        assert_eq!(agent.status, State::Done);
        assert!(agent.connection.is_empty());
        assert_eq!(agent.history.len(), 2);
        assert_eq!(agent.history[1].text, "Provider recovered");
        Ok(())
    }

    #[test]
    fn safe_reconnect_resumes_the_same_thread_once_on_both_providers() -> Result<()> {
        for claude in [false, true] {
            let mut a = fixture()?;
            a.cfg.providers[0].claude = claude;
            a.b.task_mut().unwrap().approved = vec![cdesk::secrets::key_id(&a.cfg.providers[0])];
            send(&mut a, "lose connection")?;
            until_retry(&mut a, "Retry ");
            let session = a.b.agent().unwrap().thread.clone();
            assert!(!session.is_empty());
            wait(&mut a);
            let agent = a.b.agent().unwrap();
            assert_eq!(agent.status, State::Done, "{:?}", agent.history);
            assert_eq!(agent.thread, session);
            assert!(agent.connection.is_empty());
            assert_eq!(agent.history.iter().filter(|m| m.role == "you").count(), 1);
            if claude {
                assert_eq!(agent.history.last().unwrap().text, "Reconnected to Claude");
            } else {
                assert_eq!(agent.history[1].text, "Saved partial progress");
                assert_eq!(agent.history[2].text, "Reconnected to Codex");
                assert_eq!(agent.tokens, 1200);
            }
        }
        Ok(())
    }

    #[test]
    fn steering_during_backoff_survives_and_stop_cancels_the_timer() -> Result<()> {
        let mut a = fixture()?;
        send(&mut a, "lose connection")?;
        until_retry(&mut a, "Retry ");
        std::fs::write(
            a.ws.task_dir(&a.b.task().unwrap().uid)
                .join("work/wait-for-steer"),
            "",
        )?;
        send(&mut a, "steer")?;
        wait(&mut a);
        assert_eq!(
            a.b.agent().unwrap().history.last().unwrap().text,
            "Steering accepted"
        );

        let mut a = fixture()?;
        send(&mut a, "lose connection")?;
        until_retry(&mut a, "Retry ");
        a.live[&a.b.agent().unwrap().id].send(cdesk::engine::Control::Stop)?;
        wait(&mut a);
        let agent = a.b.agent().unwrap();
        assert_eq!(agent.status, State::Interrupted);
        assert_eq!(agent.history.last().unwrap().text, "Stopped");
        assert!(agent.connection.is_empty());
        Ok(())
    }

    #[test]
    fn pre_turn_rejection_keeps_prompt_and_uncertain_actions_do_not_restart() -> Result<()> {
        let mut a = fixture()?;
        send(&mut a, "reject before start")?;
        wait(&mut a);
        assert_eq!(
            a.b.agent().unwrap().history.last().unwrap().text,
            "Original prompt received"
        );
        for (request, reason) in [
            ("drop during tool", "uncertain"),
            ("invalid auth", "authentication failed"),
        ] {
            let mut a = fixture()?;
            send(&mut a, request)?;
            wait(&mut a);
            let agent = a.b.agent().unwrap();
            assert_eq!(agent.status, State::Interrupted);
            assert!(agent.history.last().unwrap().text.contains(reason));
            assert!(agent.connection.is_empty());
        }
        Ok(())
    }

    #[test]
    fn paste_to_manual_subtask_is_readable_by_lead_and_delegated_review() -> Result<()> {
        use cdesk::clipboard::Paste;
        let mut a = fixture()?;
        key(&mut a, K::Down)?;
        assert_eq!(a.b.agent().unwrap().name, "Manual");
        a.paste(Paste::Text("  check\n\timage ".into()))?;
        a.paste(Paste::Images(vec![
            b"\x89PNG\r\n\x1a\nfixture photo".to_vec(),
        ]))?;
        a.insert("  \n");
        a.key(KeyEvent::new(K::Enter, KeyModifiers::ALT))?;
        wait(&mut a);
        assert_eq!(
            a.b.agent().unwrap().history.last().unwrap().text,
            "Codex verified image"
        );
        key(&mut a, K::Up)?;
        send(&mut a, "review shared photo")?;
        wait(&mut a);
        let t = a.b.task().unwrap();
        assert_eq!(t.agents[0].status, State::Done);
        assert_eq!(t.agents[1].name, "Photo");
        assert_eq!(
            t.agents[1].history.last().unwrap().text,
            "Read shared photo"
        );
        Ok(())
    }
    #[test]
    fn fixture_recruits_only_the_configured_number_and_preserves_manual_agents() -> Result<()> {
        let mut a = fixture()?;
        a.ws.fixture = true;
        a.cfg.max_helpers = 2;
        send(&mut a, "delegate")?;
        let start = Instant::now();
        while a.live.len() < 3 {
            a.drain();
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(10));
        }
        let t = a.b.task().unwrap();
        assert_eq!(t.agents.len(), 4);
        assert_eq!(t.agents[0].name, "main");
        assert_eq!(t.agents[1].name, "Checkout");
        assert_eq!(t.agents[2].name, "Retries");
        assert_eq!(t.agents[3].name, "Manual");
        wait(&mut a);
        let t = a.b.task().unwrap();
        assert!(
            t.agents[..3]
                .iter()
                .all(|worker| worker.status == State::Done)
        );
        assert_eq!(t.agents[3].status, State::Idle);
        assert!(
            t.agents[0]
                .history
                .iter()
                .any(|m| m.role == "Retries" && m.text.contains("charge"))
        );
        Ok(())
    }
    #[test]
    fn real_board_scopes_parallel_helpers_and_routes_their_results() -> Result<()> {
        let mut a = fixture()?;
        send(&mut a, "crew-request")?;
        key(&mut a, K::Down)?;
        assert_eq!(a.b.agent().unwrap().name, "Manual");
        wait(&mut a);
        assert!(a.live.is_empty() && a.questions.is_empty());
        assert_eq!(a.b.agent().unwrap().name, "Manual");
        let t = a.b.task().unwrap();
        assert_eq!(
            t.agents.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["main", "Probe", "Probe2", "Review", "Manual"]
        );
        for (a, model) in
            t.agents
                .iter()
                .zip(["lead-model", "test-model", "fix-model", "review-model"])
        {
            assert_eq!(a.status, State::Done, "{:?}", a.history);
            assert_eq!(a.model.name, model);
            assert_eq!(a.tokens, 1200);
            assert!(
                a.history
                    .iter()
                    .all(|m| !m.text.contains("CDESK_SPECIALIST"))
            );
        }
        assert_eq!(t.agents[1].model.effort, "low");
        assert_eq!(
            t.agents[0].history.last().unwrap().text,
            "Lead verified crew"
        );
        assert_eq!(t.agents[1].history.last().unwrap().text, "Tests passed");
        assert!(view(&a, 140, 30).contains("Probe test-model low"));
        let saved: Task = serde_json::from_str(&serde_json::to_string(t)?)?;
        assert_eq!(saved.agents[1].specialty, Some(Specialty::Test));
        assert_eq!(a.b.template().task().unwrap().agents.len(), 2);
        a.b.task_mut().unwrap().selected = 0;
        send(&mut a, "crew-request")?;
        wait(&mut a);
        assert_eq!(a.b.task().unwrap().agents.len(), 5);
        assert_eq!(a.b.task().unwrap().agents[1].id, saved.agents[1].id);
        Ok(())
    }
    #[test]
    fn lead_receives_summary_and_can_open_full_specialist_and_monitor_reports() -> Result<()> {
        for request in ["detailed-handoff", "watch-handoff"] {
            let mut a = fixture()?;
            send(&mut a, request)?;
            wait(&mut a);
            let task = a.b.task().unwrap();
            let parent = &task.agents[0];
            assert_eq!(
                parent.history.last().unwrap().text,
                "Lead read the final evidence",
                "{:?}",
                parent.history
            );
            let brief = &parent
                .history
                .iter()
                .find(|m| m.role == "Evidence")
                .unwrap()
                .text;
            assert!(brief.starts_with("The last check failed. Hold release.\n\n[Full report]("));
            assert!(!brief.contains("Device measurements.") && !brief.contains('…'));
            let full = &task.agents[1].history.last().unwrap().text;
            assert!(full.ends_with("FINAL EVIDENCE"));
            let path = brief
                .split_once("[Full report](")
                .unwrap()
                .1
                .strip_suffix(')')
                .unwrap()
                .to_owned();
            let file = a.ws.task_dir(&task.uid).join("work").join(&path);
            assert_eq!(&std::fs::read_to_string(file)?, full);
            a.ws.save_board(&a.b)?;
            a.b = a.ws.board()?;
            cdesk::selection::Target::Source(path.into(), 1).follow(&mut a)?;
            assert_eq!(
                a.file_view.as_ref().unwrap().lines.last().unwrap(),
                "FINAL EVIDENCE"
            );
        }
        Ok(())
    }
    #[test]
    fn lead_reuses_relevant_sessions_across_batches_and_restarts() -> Result<()> {
        let mut a = fixture()?;
        a.cfg.routes[3].name = "continuity-model".into();
        send(&mut a, "review-retry-flow")?;
        wait(&mut a);
        let t = a.b.task().unwrap();
        assert_eq!(t.agents.len(), 3, "{:?}", t.agents);
        let audit = &t.agents[1];
        assert_eq!(audit.name, "Audit");
        assert_eq!(audit.thread, "review-session");
        assert_eq!(audit.history.last().unwrap().text, "Resumed audit");
        let id = audit.id.clone();
        a.b.task_mut().unwrap().agents[1]
            .notes
            .push("PRIVATE".into());
        a.ws.save_board(&a.b)?;
        a.b = a.ws.board()?;
        send(&mut a, "separate-opinion")?;
        wait(&mut a);
        let t = a.b.task().unwrap();
        assert_eq!(t.agents.len(), 4);
        assert_eq!(t.agents[2].name, "Safety");
        assert_eq!(
            t.agents[2].history.last().unwrap().text,
            "Independent opinion"
        );
        send(&mut a, "pick-earlier-reviewer")?;
        wait(&mut a);
        let t = a.b.task().unwrap();
        assert_eq!(t.agents.len(), 4);
        assert_eq!(t.agents[1].id, id);
        assert_eq!(
            t.agents[1]
                .history
                .iter()
                .filter(|m| m.text == "Resumed audit")
                .count(),
            2
        );
        assert_eq!(
            t.agents[2].history.last().unwrap().text,
            "Independent opinion"
        );
        assert_eq!(t.agents[0].status, State::Done);
        Ok(())
    }
    #[test]
    fn one_helper_can_finish_while_another_awaits_provider_approval() -> Result<()> {
        let mut a = fixture()?;
        let claude = &mut a.cfg.providers[1];
        claude.auto = true;
        claude.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
        a.cfg.routes[2] = Model {
            provider: 1,
            name: "claude-mock".into(),
            effort: "high".into(),
        };
        send(&mut a, "cross-provider")?;
        wait(&mut a);
        assert!(a.questions[0].request.approval);
        let start = Instant::now();
        while a.b.task().unwrap().agents[2].status != State::Done {
            assert!(start.elapsed() < Duration::from_secs(8));
            a.drain();
            std::thread::sleep(Duration::from_millis(10));
        }
        let t = a.b.task().unwrap();
        assert_eq!(t.agents[1].status, State::Waiting);
        assert_eq!(t.agents[1].model.provider, 1);
        assert_eq!(t.agents[2].model.name, "test-model");
        assert_eq!(t.agents[0].status, State::Running);
        a.live[&t.agents[0].id].send(cdesk::engine::Control::Steer("Only docs now".into()))?;
        key(&mut a, K::Char('y'))?;
        wait(&mut a);
        let t = a.b.task().unwrap();
        assert_eq!(t.agents[1].thread, "claude-test");
        assert_eq!(t.agents[0].thread, "lead-session");
        assert_eq!(
            t.agents[0].history.last().unwrap().text,
            "Checked both reports and steering"
        );
        Ok(())
    }
    #[test]
    fn lead_resolves_helper_question_and_direct_follow_up_still_prompts() -> Result<()> {
        let mut a = fixture()?;
        send(&mut a, "child-question")?;
        wait(&mut a);
        assert!(a.live.is_empty() && a.questions.is_empty());
        let t = a.b.task().unwrap();
        assert_eq!(t.agents[1].status, State::Blocked);
        assert_eq!(
            t.agents[0].history.last().unwrap().text,
            "Lead selected unit tests from the plan"
        );
        assert!(
            t.agents[0]
                .history
                .iter()
                .any(|m| m.role == "Scope" && m.text.contains("Which suite?"))
        );
        assert!(!t.agents[1].history.iter().any(|m| m.role == "you"));
        assert_eq!(
            t.agents[1]
                .history
                .iter()
                .filter(|m| m.text.contains("Which suite?"))
                .count(),
            1
        );
        let helper = t.agents[1].id.clone();
        a.ws.save_board(&a.b)?;
        a.b = a.ws.board()?;
        key(&mut a, K::Down)?;
        send(&mut a, "report-question")?;
        wait(&mut a);
        assert!(matches!(&a.questions[0].kind, cdesk::app::Decision::Reply(id) if id == &helper));
        Ok(())
    }
    #[test]
    fn native_questions_go_to_lead_who_can_ask_one_remaining_question() -> Result<()> {
        let mut a = fixture()?;
        send(&mut a, "native-question")?;
        wait(&mut a);
        assert_eq!(a.questions.len(), 1);
        let t = a.b.task().unwrap();
        assert_eq!(t.agents[1].status, State::Blocked);
        assert!(!t.agents[1].thread.is_empty());
        assert_eq!(t.agents[0].status, State::Waiting);
        assert!(
            matches!(&a.questions[0].kind, cdesk::app::Decision::Reply(id) if id == &t.agents[0].id)
        );
        assert_eq!(
            a.questions[0].request.prompt,
            "Where should I run the tests?"
        );
        assert_eq!(a.questions[0].request.options, ["Staging", "Local"]);
        key(&mut a, K::Char('b'))?;
        wait(&mut a);
        assert!(a.live.is_empty() && a.questions.is_empty());
        assert!(
            a.b.agent()
                .unwrap()
                .history
                .iter()
                .any(|m| m.role == "you" && m.text == "Local")
        );
        Ok(())
    }

    #[test]
    fn lead_receives_monitor_questions_and_runtime_errors_even_without_wait() -> Result<()> {
        for (request, expected) in [
            ("background-question", "Lead chose the API"),
            ("background-failure", "Lead received service error"),
        ] {
            let mut a = fixture()?;
            send(&mut a, request)?;
            wait(&mut a);
            assert!(a.live.is_empty() && a.questions.is_empty());
            let t = a.b.task().unwrap();
            assert_eq!(t.agents[1].status, State::Blocked);
            assert_eq!(t.agents[0].history.last().unwrap().text, expected);
            assert_eq!(
                t.agents[0]
                    .history
                    .iter()
                    .filter(|m| m.role == "Logs")
                    .count(),
                1
            );
        }
        Ok(())
    }

    #[test]
    fn monitor_blocker_reaches_the_lead_while_other_watches_continue() -> Result<()> {
        let mut a = fixture()?;
        send(&mut a, "parallel-watches")?;
        let start = Instant::now();
        loop {
            a.drain();
            let task = a.b.task().unwrap();
            if task.agents[0]
                .history
                .last()
                .is_some_and(|m| m.text == "Lead chose the API")
                && a.live.len() == 1
            {
                break;
            }
            assert!(
                a.questions.is_empty() && start.elapsed() < Duration::from_secs(10),
                "{:?}",
                task.agents
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let boot =
            a.b.task()
                .unwrap()
                .agents
                .iter()
                .find(|a| a.name == "Boot")
                .unwrap();
        assert_eq!(boot.status, State::Running);
        a.live[&boot.id].send(cdesk::engine::Control::Stop)?;
        wait(&mut a);
        assert!(a.live.is_empty() && a.questions.is_empty());
        let t = a.b.task().unwrap();
        assert_eq!(t.agents[1].status, State::Interrupted);
        assert_eq!(t.agents[0].history.last().unwrap().role, "Boot");
        Ok(())
    }
    #[test]
    fn real_command_approval_still_requires_user_and_denied_watch_stays_stopped() -> Result<()> {
        for request in ["command-consent", "background-consent"] {
            let mut a = fixture()?;
            send(&mut a, request)?;
            wait(&mut a);
            assert_eq!(a.questions.len(), 1);
            assert!(a.questions[0].request.approval);
            assert!(a.questions[0].request.prompt.contains("fixture example"));
            key(&mut a, K::Char('n'))?;
            wait(&mut a);
            assert!(a.live.is_empty() && a.questions.is_empty());
            if request == "background-consent" {
                assert_eq!(
                    a.b.agent().unwrap().history.last().unwrap().text,
                    "Denied command"
                );
            }
        }
        Ok(())
    }
    #[test]
    fn monitor_is_independent_and_wakes_lead_after_dependent_work() -> Result<()> {
        let mut a = fixture()?;
        send(&mut a, "boot-and-verify")?;
        let start = Instant::now();
        loop {
            a.drain();
            let t = a.b.task().unwrap();
            if t.agents[0].status == State::Done
                && t.agents[1]
                    .history
                    .iter()
                    .any(|m| m.role == "monitor" && m.text.ends_with("Ready"))
            {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "{:?}", t.agents);
            std::thread::sleep(Duration::from_millis(15));
        }
        let t = a.b.task().unwrap();
        assert_eq!(t.agents[1].name, "Boot");
        assert_eq!(t.agents[1].model.name, "monitor-model");
        assert_eq!(t.agents[1].specialty, Some(Specialty::Monitor));
        assert_eq!(t.agents[1].status, State::Running);
        let lead = t.agents[0].id.clone();
        assert!(!a.live.contains_key(&lead));
        let before = view(&a, 130, 32);
        assert!(!before.contains("Starting VM") && before.contains("Ready"));
        send(&mut a, "work on documentation now")?;
        let start = Instant::now();
        while a.live.contains_key(&lead) {
            a.drain();
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            a.b.agent().unwrap().history.last().unwrap().text,
            "Lead completed"
        );
        assert_eq!(a.live.len(), 1);
        key(&mut a, K::Down)?;
        let monitor = a.b.agent().unwrap();
        assert_eq!(
            monitor.history.last().unwrap().text,
            "Starting VM\nBooted\nReady"
        );
        let log = view(&a, 130, 32);
        assert_eq!(log.matches("Monitor log").count(), 1);
        assert!(!log.contains("secret line"));
        send(&mut a, "steer")?;
        wait(&mut a);
        let t = a.b.task().unwrap();
        assert!(a.live.is_empty() && a.questions.is_empty());
        assert_eq!(t.selected, 1);
        assert_eq!(t.agents[0].history.last().unwrap().text, "Boot verified");
        assert_eq!(
            t.agents[0]
                .history
                .iter()
                .filter(|m| m.role == "Boot")
                .count(),
            1
        );
        assert!(
            !t.agents[0]
                .history
                .iter()
                .any(|m| m.role == "monitor" || m.role == "monitor-result")
        );
        Ok(())
    }
    #[test]
    fn only_lead_can_recruit_and_zero_disables_it() -> Result<()> {
        let mut a = fixture()?;
        a.cfg.max_helpers = 0;
        send(&mut a, "delegate")?;
        wait(&mut a);
        assert_eq!(a.b.task().unwrap().agents.len(), 2);
        a.cfg.max_helpers = 1;
        key(&mut a, K::Down)?;
        send(&mut a, "delegate")?;
        wait(&mut a);
        assert_eq!(a.b.task().unwrap().agents.len(), 2);
        key(&mut a, K::Up)?;
        send(&mut a, "nested-request")?;
        wait(&mut a);
        let t = a.b.task().unwrap();
        assert_eq!(t.agents.len(), 3);
        assert_eq!(t.agents[1].status, State::Blocked);
        assert_eq!(t.agents[0].status, State::Done);
        Ok(())
    }
}

#[test]
fn manual_subtask_and_legacy_keys_survive_restart() -> Result<()> {
    let mut a = App::new(Workspace::fixture()?)?;
    let mut old = Settings::default();
    old.keys.remove("Subtask");
    old.keys.insert("Agent".into(), "a".into());
    old.keys.insert("Restore".into(), "u".into());
    save(&a.ws.settings_path(), &old)?;
    a.cfg = a.ws.settings()?;
    assert_eq!(a.cfg.keys["Subtask"], "u");
    assert_eq!(a.cfg.keys["Restore"], "U");
    assert!(!a.cfg.keys.contains_key("Agent"));
    key(&mut a, K::Char('a'))?;
    assert!(a.form.is_none());
    key(&mut a, K::Char('u'))?;
    assert!(view(&a, 140, 32).contains("New subtask name"));
    a.insert("Probe");
    key(&mut a, K::Enter)?;
    assert!(a.composer().is_some());
    let agent = a.b.agent().unwrap();
    assert!(agent.manual_subtask && agent.is_subtask());
    assert!(
        a.b.template()
            .task()
            .unwrap()
            .agents
            .iter()
            .any(|s| s.name == "Probe" && s.is_subtask())
    );
    old.keys.insert("Agent".into(), "k".into());
    save(&a.ws.settings_path(), &old)?;
    let cfg = a.ws.settings()?;
    assert_eq!(cfg.keys["Subtask"], "k");
    assert_eq!(cfg.keys["Restore"], "u");
    Ok(())
}
#[test]
fn direct_watches_use_the_configured_limit_and_do_not_replace_busy_rows() -> Result<()> {
    let mut a = App::new(Workspace::fixture()?)?;
    a.cfg.max_helpers = 2;
    for prompt in ["monitor gateway", "watch payments"] {
        key(&mut a, K::Enter)?;
        a.insert(prompt);
        a.key(KeyEvent::new(K::Enter, KeyModifiers::ALT))?;
    }
    assert_eq!(a.live.len(), 2);
    let t = a.b.task().unwrap();
    assert_eq!(t.agents[1].name, "Monitor");
    assert_eq!(t.agents[2].name, "Monitor2");
    assert_eq!(t.selected, 0);
    key(&mut a, K::Enter)?;
    a.insert("monitor third");
    let result = a.key(KeyEvent::new(K::Enter, KeyModifiers::ALT));
    assert!(result.is_err() || a.message.contains("busy"));
    assert_eq!(a.live.len(), 2);
    Ok(())
}

#[test]
fn provider_toggle_and_refresh_are_inactive_in_the_model_checklist() -> Result<()> {
    let mut a = App::new(Workspace::fixture()?)?;
    a.screen = Screen::Connections;
    for i in [0, 2] {
        a.menu = i;
        let enabled = a.cfg.providers[i].auto;
        key(&mut a, K::Right)?;
        key(&mut a, K::Down)?;
        for (width, height) in [(52, 14), (100, 30)] {
            let screen = view(&a, width, height);
            assert!(!screen.contains("Refresh models"));
            assert_eq!(screen.matches("for harness").count(), 1);
            assert!(screen.contains("Space  Disable for harness"));
        }
        for c in ['a', 'A', 'r', 'R'] {
            a.message.clear();
            key(&mut a, K::Char(c))?;
            assert!(a.message.is_empty());
            assert_eq!(a.cfg.providers[i].auto, enabled);
            assert!(view(&a, 80, 24).contains("> [x] gpt-5-mini"));
        }
        key(&mut a, K::Left)?;
        assert!(view(&a, 80, 24).contains("Refresh models"));
        key(&mut a, K::Char('A'))?;
        assert_ne!(a.cfg.providers[i].auto, enabled);
        key(&mut a, K::Char('R'))?;
        assert!(a.message.contains("Using sample models"));
    }
    Ok(())
}

#[test]
fn master_switch_preserves_model_choices_for_cli_and_api() -> Result<()> {
    let mut a = App::new(Workspace::fixture()?)?;
    a.ws.fixture = false;
    for k in [K::Esc, K::Down, K::Enter] {
        key(&mut a, k)?;
    }
    for i in [0, 2] {
        assert_eq!(a.menu, i);
        let enabled = a.cfg.providers[i].auto;
        key(&mut a, K::Right)?;
        key(&mut a, K::Down)?;
        assert_eq!(a.menu, i);
        assert!(view(&a, 52, 14).contains("> [x] gpt-5-mini"));
        key(&mut a, K::Char(' '))?;
        assert_eq!(a.cfg.providers[i].auto, enabled);
        let screen = view(&a, 90, 24);
        assert!(screen.contains("> [ ] gpt-5-mini"));
        assert!(screen.contains("2/3 selected"));
        assert!(screen.contains("Space  Enable for harness"));
        key(&mut a, K::Enter)?;
        assert!(view(&a, 90, 24).contains("> [x] gpt-5-mini"));
        key(&mut a, K::Enter)?;
        key(&mut a, K::Left)?;
        if !enabled {
            key(&mut a, K::Char('A'))?;
        }
        key(&mut a, K::Char('a'))?;
        assert!(!a.cfg.providers[i].harness_allows("gpt-5.4"));
        key(&mut a, K::Char('A'))?;
        assert!(a.cfg.providers[i].harness_allows("gpt-5.4"));
        assert!(!a.cfg.providers[i].harness_allows("gpt-5-mini"));
        key(&mut a, K::Right)?;
        key(&mut a, K::Esc)?;
        assert_eq!(a.screen, Screen::Connections);
        if i == 0 {
            assert!(a.cfg.providers[2].harness_excluded.is_empty());
            key(&mut a, K::Down)?;
            key(&mut a, K::Down)?;
        }
    }
    a.save()?;
    let cfg = a.ws.settings()?;
    for i in [0, 2] {
        assert!(cfg.providers[i].auto);
        assert!(!cfg.providers[i].harness_allows("gpt-5-mini"));
    }
    Ok(())
}

#[test]
fn large_catalog_scrolls_and_all_pickers_hide_excluded_models() -> Result<()> {
    let mut a = App::new(Workspace::fixture()?)?;
    a.screen = Screen::Connections;
    a.cfg.providers[0].models = (0..200).map(|i| format!("model-{i:03}")).collect();
    for k in [K::Right, K::End, K::Char(' ')] {
        key(&mut a, k)?;
    }
    assert!(view(&a, 52, 14).contains("> [ ] model-199"));
    key(&mut a, K::PageUp)?;
    assert!(view(&a, 80, 24).contains("> [x] model-189"));
    key(&mut a, K::Home)?;
    assert!(view(&a, 80, 24).contains("> [x] model-000"));
    key(&mut a, K::Esc)?;
    key(&mut a, K::Esc)?;
    assert_eq!(a.screen, Screen::Menu);
    for i in [0, 1, 2, 4, 5] {
        a.model_target = ModelTarget::Route(i);
        assert_eq!(a.list().len(), 199);
        assert!(!a.list().contains(&"model-199".into()));
    }
    a.cfg.providers[0].auto = false;
    assert!(a.list().is_empty());
    for target in [
        ModelTarget::Route(3),
        ModelTarget::AllTasks,
        ModelTarget::NewTask,
        ModelTarget::Task,
    ] {
        a.model_target = target;
        assert!(!a.list().contains(&"model-199".into()));
        assert!(a.list().contains(&"model-198".into()));
    }
    Ok(())
}

#[test]
fn review_and_agent_pickers_respect_claude_checks_with_harness_off() -> Result<()> {
    let mut a = App::new(Workspace::fixture()?)?;
    a.cfg.providers.truncate(2);
    let p = &mut a.cfg.providers[1];
    p.auto = false;
    p.models = [
        "default",
        "opus",
        "fable",
        "sonnet",
        "haiku",
        "claude-opus-5",
    ]
    .map(String::from)
    .into();
    p.harness_excluded = ["default", "sonnet", "haiku", "claude-opus-5"]
        .map(String::from)
        .into();
    a.cfg.routes[3] = Model {
        provider: 1,
        name: "fable".into(),
        ..Default::default()
    };
    a.cfg.providers[0]
        .harness_excluded
        .insert("gpt-5-mini".into());
    for code in [
        K::Char('m'),
        K::Home,
        K::Down,
        K::Down,
        K::Down,
        K::Down,
        K::Enter,
    ] {
        key(&mut a, code)?;
    }
    assert!(matches!(a.model_target, ModelTarget::Route(3)));
    assert_eq!(a.list(), ["gpt-5.3-codex", "gpt-5.4", "opus", "fable"]);
    let review = view(&a, 90, 26);
    assert!(review.contains("Codex   CLI") && review.contains("Claude Code   CLI"));
    assert!(review.contains("> fable") && !review.contains("sonnet"));
    key(&mut a, K::Esc)?;
    key(&mut a, K::Home)?;
    key(&mut a, K::Enter)?;
    assert!(matches!(a.model_target, ModelTarget::AllTasks));
    assert!(!a.list().contains(&"gpt-5-mini".into()));
    assert_eq!(
        a.list(),
        ["Disabled", "gpt-5.3-codex", "gpt-5.4", "opus", "fable"]
    );
    for c in "sonnet".chars() {
        key(&mut a, K::Char(c))?;
    }
    assert_eq!(a.list().len(), 5);
    assert!(!view(&a, 90, 26).contains("sonnet"));
    assert!(a.cfg.agent_override.is_none());
    key(&mut a, K::Left)?;
    key(&mut a, K::Right)?;
    assert_eq!(a.menu, 0);
    for _ in 0..3 {
        key(&mut a, K::Down)?;
    }
    assert!(view(&a, 90, 26).contains("> opus"));
    key(&mut a, K::Enter)?;
    let choice = a.cfg.agent_override.as_ref().unwrap();
    assert_eq!((choice.provider, choice.name.as_str()), (1, "opus"));
    assert!(!a.cfg.providers[1].auto);
    assert_eq!(a.cfg.routes[3].name, "fable");
    Ok(())
}

#[test]
fn all_models_unchecked_keeps_override_reset_available_and_subscriptions_editable() -> Result<()> {
    let mut a = App::new(Workspace::fixture()?)?;
    for p in &mut a.cfg.providers {
        p.harness_excluded = p.models.iter().cloned().collect();
    }
    a.screen = Screen::Picker;
    for target in [
        ModelTarget::NewTask,
        ModelTarget::Task,
        ModelTarget::AllTasks,
        ModelTarget::Route(3),
    ] {
        a.model_target = target;
        let frame = view(&a, 80, 24);
        assert!(frame.contains("No models checked"));
        assert!(!frame.contains("gpt-5-mini"));
        match target {
            ModelTarget::NewTask | ModelTarget::Task => assert_eq!(a.list(), ["Use Settings"]),
            ModelTarget::AllTasks => assert_eq!(a.list(), ["Disabled"]),
            _ => assert!(a.list().is_empty()),
        }
    }
    a.screen = Screen::Connections;
    key(&mut a, K::Right)?;
    assert!(view(&a, 80, 24).contains("[ ] gpt-5-mini"));
    key(&mut a, K::Down)?;
    key(&mut a, K::Char(' '))?;
    assert_eq!(a.list(), ["gpt-5-mini"]);
    Ok(())
}

#[test]
fn provider_groups_are_skipped_by_arrows_and_duplicates_keep_their_own_effort() -> Result<()> {
    let mut a = App::new(Workspace::fixture()?)?;
    let shared = "shared-model";
    for (i, p) in a.cfg.providers.iter_mut().enumerate() {
        p.models = vec![shared.into()];
        p.auto = i == 0 || i == 2;
        p.preferred_efforts
            .insert(shared.into(), if i == 0 { "low" } else { "high" }.into());
    }
    a.cfg.routes[0] = Model {
        provider: 0,
        name: shared.into(),
        effort: "medium".into(),
    };
    for k in [K::Char('m'), K::Enter] {
        key(&mut a, k)?;
    }
    assert_eq!(a.list(), [shared, shared]);
    let frame = view(&a, 52, 14);
    assert!(frame.contains("Codex   CLI") && frame.contains("OpenAI   API"));
    assert!(!frame.contains("Claude Code") && !frame.contains("Anthropic"));
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    let m = &a.cfg.routes[0];
    assert_eq!(
        (m.provider, m.name.as_str(), m.effort.as_str()),
        (2, shared, "high")
    );
    key(&mut a, K::Home)?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.list().len(), 5);
    key(&mut a, K::End)?;
    let frame = view(&a, 52, 14);
    assert!(frame.contains("Anthropic   API") && frame.contains("> shared-model"));
    key(&mut a, K::Home)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Tab)?;
    assert_eq!(a.model_choices()[a.menu].provider, Some(1));
    key(&mut a, K::BackTab)?;
    assert_eq!(a.model_choices()[a.menu].provider, Some(0));
    key(&mut a, K::BackTab)?;
    assert_eq!(a.model_choices()[a.menu].provider, Some(3));
    let frame = view(&a, 80, 24);
    assert!(frame.contains("Codex   CLI"));
    assert!(frame.contains("Anthropic   API"));
    key(&mut a, K::Enter)?;
    assert_eq!(a.cfg.agent_override.unwrap().provider, 3);
    Ok(())
}
