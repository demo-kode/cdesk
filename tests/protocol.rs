#![cfg(feature = "fixtures")]
use cdesk::{
    data::*,
    engine::{Control, Run, Update, catalog},
    secrets,
};
use std::{sync::mpsc, time::Duration};
fn run(claude: bool, msg: &str) -> (String, u64, State) {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    std::fs::create_dir(path.join("work")).unwrap();
    let mut settings = Settings::default();
    let p = &mut settings.providers[0];
    p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
    p.claude = claude;
    let found = catalog(path, p).unwrap();
    let (models, efforts) = (found.models, found.efforts);
    assert_eq!(models, if claude { ["claude-mock"] } else { ["mock"] });
    if !claude {
        assert_eq!(efforts["mock"], ["high"]);
    }
    let identity = secrets::key_id(p);
    let (tx, rx) = mpsc::channel();
    let (ctl, input) = mpsc::channel();
    let mut task = Task::new("Tester", Model::default());
    let mut live = std::collections::HashMap::new();
    Run {
        agent: task.agents[0].clone(),
        delegated: false,
        task_context: None,
        settings,
        tx,
        input,
        home: path.to_owned(),
        root: path.to_owned(),
        dir: path.to_owned(),
        grants: vec![identity],
        fixture: false,
    }
    .start(msg.into());
    let mut tokens = 0;
    let mut context = ContextUsage::default();
    let mut log = String::new();
    loop {
        let (id, event) = rx
            .recv_timeout(Duration::from_secs(12))
            .expect("CLI timed out");
        let lead = id == task.agents[0].id;
        match event {
            Update::Recruit(req) => req.assign(&mut task, &mut live),
            Update::Finished(..) if !lead => {
                live.remove(&id);
            }
            Update::Say(..) | Update::Context(_) if !lead => {}
            Update::Say(role, txt) => {
                if role == "monitor" {
                    ctl.send(Control::Steer("steer".into())).unwrap();
                }
                log += &txt;
            }
            Update::Question(request) => {
                assert!(request.approval);
                assert!(request.prompt.contains("fixture example"));
                assert!(!request.prompt.contains("null"));
                ctl.send(Control::Answer(Some(1), "No".into())).unwrap();
            }
            Update::Tokens(n) => tokens += n,
            Update::Context(usage) => context = usage,
            Update::Finished(state, detail) => {
                assert!(detail.is_empty(), "{detail}");
                let expected = if claude {
                    (90, 200_000)
                } else {
                    (320, 128_000)
                };
                assert_eq!(context.used.zip(context.limit), Some(expected));
                return (log, tokens, state);
            }
            _ => {}
        }
    }
}
#[test]
fn question_after_a_report_stops_both_clis_for_input() {
    for claude in [false, true] {
        let (text, _, status) = run(claude, "report-question");
        assert_eq!(status, State::Waiting);
        assert!(text.starts_with("Checks completed."));
        assert!(text.contains("How should I create"));
        assert!(text.ends_with("C) Keep the plan"));
        assert!(!text.contains("NEEDS_INPUT"));
    }
}
#[test]
fn codex_steering() {
    let (text, n, state) = run(false, "monitor");
    assert_eq!(text, "p95 32msSteering accepted");
    assert_eq!(n, 1200);
    assert_eq!(state, State::Done);
}
#[test]
fn codex_approval() {
    assert_eq!(run(false, "approval").0, "Denied command");
}
#[test]
fn codex_specialist() {
    let (text, n, _) = run(false, "delegate");
    assert!(text.contains("Specialist passed") && text.ends_with("Lead completed"));
    assert!(!text.contains("ignore this"));
    assert_eq!(n, 2400);
}
#[test]
fn claude_messages() {
    let (text, n, _) = run(true, "hello");
    assert_eq!(text, "Claude mock answer");
    assert_eq!(n, 153);
}
