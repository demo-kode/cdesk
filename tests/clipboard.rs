use anyhow::Result;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use cdesk::{app::App, clipboard::Paste, data::*, ui};
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};
use ratatui::{Terminal, backend::TestBackend};
use std::fs;

fn png() -> Vec<u8> {
    STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=").unwrap()
}
fn key(a: &mut App, k: K) -> Result<()> {
    a.key(KeyEvent::new(k, M::NONE))
}
fn send(a: &mut App) -> Result<()> {
    a.key(KeyEvent::new(K::Enter, M::ALT))
}
fn fixture() -> Result<App> {
    App::new(Workspace::fixture()?)
}
fn shared(a: &App) -> std::path::PathBuf {
    a.ws.task_dir(&a.b.task().unwrap().uid)
        .join("work")
        .join(".cdesk-attachments")
}
fn paste_example(a: &mut App) -> Result<()> {
    a.paste(Paste::Text("  check\r\n\timage ".into()))?;
    a.paste(Paste::Images(vec![png()]))?;
    a.paste(Paste::Text("  \r\n".into()))?;
    Ok(())
}
fn render(a: &App) -> Result<(String, Vec<ui::VisibleLink>)> {
    let mut t = Terminal::new(TestBackend::new(110, 32))?;
    let mut links = Vec::new();
    t.draw(|f| ui::draw_with_links(f, a, &mut links))?;
    Ok((
        t.backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect(),
        links,
    ))
}

#[test]
fn line_boxes_scroll_and_secrets_stay_masked() -> Result<()> {
    let mut a = fixture()?;
    key(&mut a, K::Esc)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    key(&mut a, K::Char('n'))?;
    let name = format!("start{}field-end", "長".repeat(80));
    a.paste(Paste::Text(format!("{name}\r\n")))?;
    let (view, _) = render(&a)?;
    assert!(view.contains("> …") && view.contains("field-end"));
    assert!(!view.contains("start長") && !view.contains("Ctrl+V"));
    key(&mut a, K::Home)?;
    assert!(render(&a)?.0.contains("> start長"));
    key(&mut a, K::Esc)?;
    a.cfg.providers[a.menu].url = "https://example.org".into();
    key(&mut a, K::Char('k'))?;
    a.paste(Paste::Text("sample-secret\r\n".into()))?;
    key(&mut a, K::Left)?;
    let (view, _) = render(&a)?;
    assert!(view.contains("> •••••••••••••"));
    assert!(!view.contains("sample-secret"));
    assert_eq!(a.form.as_ref().unwrap().input.text, "sample-secret");
    Ok(())
}

#[test]
fn picker_uses_the_former_search_row_for_model_choices() -> Result<()> {
    let mut a = fixture()?;
    key(&mut a, K::Char('n'))?;
    assert!(!render(&a)?.0.contains("Ctrl+V"));
    key(&mut a, K::F(3))?;
    a.paste(Paste::Text("gpt".into()))?;
    let mut term = Terminal::new(TestBackend::new(80, 24))?;
    term.draw(|frame| ui::draw(frame, &a))?;
    let buf = term.backend().buffer();
    assert_eq!(buf[(2, 6)].symbol(), ">");
    assert_eq!(buf[(4, 6)].symbol(), "U"); // Use Settings
    assert!(!render(&a)?.0.contains("filter"));
    assert!(a.focused_input().is_none());
    Ok(())
}

#[test]
fn multiline_paste_preserves_format_and_attaches_real_file() -> Result<()> {
    let mut a = fixture()?;
    paste_example(&mut a)?;
    let draft = a.composer().unwrap();
    assert_eq!(draft.input.text, "  check\n\timage [Image #1]  \n");
    let path = draft.input.images[0].link.path.clone();
    assert_eq!(fs::read(&path)?, png());
    let (text, links) = render(&a)?;
    assert!(text.contains("    image [Image #1]"));
    assert!(!text.contains("Ctrl+V"));
    assert!(!a.help_items().iter().any(|(key, _)| *key == "Ctrl+V"));
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].file, path);
    let copy = shared(&a).join(path.file_name().unwrap());
    assert!(!copy.exists());
    send(&mut a)?;
    assert_eq!(fs::read(&copy)?, png());
    fs::write(&copy, b"changed inside the task")?;
    assert_eq!(fs::read(&path)?, png());
    let msg = a.b.agent().unwrap().history.last().unwrap();
    assert_eq!(msg.text, "  check\n\timage [Image #1]  \n");
    assert_eq!(msg.images[0].path, path);
    assert!(path.exists());
    let (_, links) = render(&a)?;
    assert_eq!(links[0].file, path);
    let json = serde_json::to_string(&a.b)?;
    assert!(!json.contains("iVBOR"));
    let restored: Board = serde_json::from_str(&json)?;
    assert_eq!(
        restored.agent().unwrap().history.last().unwrap().images[0].path,
        path
    );
    assert!(!serde_json::to_string(&a.b.template())?.contains("attachments"));
    Ok(())
}
#[test]
fn attachments_are_atomic_and_cancel_cleans_draft_files() -> Result<()> {
    let mut a = fixture()?;
    a.paste(Paste::Images(vec![png(), png()]))?;
    let first = a.composer().unwrap().input.images[0].link.path.clone();
    let second = a.composer().unwrap().input.images[1].link.path.clone();
    key(&mut a, K::Left)?;
    a.insert("é 🎨");
    key(&mut a, K::Delete)?;
    assert!(!second.exists());
    assert_eq!(a.composer().unwrap().input.text, "[Image #1]é 🎨");
    key(&mut a, K::Home)?;
    a.insert("漢");
    assert_eq!(a.composer().unwrap().input.images[0].link.start, "漢".len());
    key(&mut a, K::Right)?;
    key(&mut a, K::Backspace)?;
    assert_eq!(a.composer().unwrap().input.text, "漢é 🎨");
    assert!(!first.exists());
    a.paste(Paste::Images(vec![png()]))?;
    let unsent = a.composer().unwrap().input.images[0].link.path.clone();
    key(&mut a, K::Esc)?;
    assert!(!unsent.exists());
    assert!(!shared(&a).exists());
    Ok(())
}

#[test]
fn closed_steering_channel_leaves_the_attachment_in_the_draft_only() -> Result<()> {
    let mut a = fixture()?;
    paste_example(&mut a)?;
    let original = a.composer().unwrap().input.images[0].link.path.clone();
    let id = a.b.agent().unwrap().id.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    drop(rx);
    a.live.insert(id.clone(), tx);
    assert!(send(&mut a).is_err());
    assert!(original.is_file());
    assert_eq!(fs::read_dir(shared(&a))?.count(), 0);
    a.live.remove(&id);
    send(&mut a)?;
    assert_eq!(fs::read_dir(shared(&a))?.count(), 1);
    Ok(())
}

#[test]
fn reopened_task_recovers_only_its_own_sent_files_from_history() -> Result<()> {
    use cdesk::clipboard::stage_attachments;
    let mut a = fixture()?;
    let files = stage_attachments(
        &a.ws.home,
        Paste::Files(vec![
            ("one.png".into(), png()),
            ("notes.txt".into(), b"sent text".to_vec()),
            ("elsewhere.png".into(), png()),
            ("missing.png".into(), png()),
        ]),
        &[],
    )?;
    let link = |i: usize| files[i].link.clone();
    let mut msg = Message::from("[Image #1]");
    msg.images = vec![link(3), link(0), link(1)];
    fs::remove_file(&msg.images[0].path)?;
    let mut previous = Agent::new("Prior", Model::default());
    previous.history.push(msg);
    a.b.task_mut().unwrap().agents.push(previous);
    key(&mut a, K::Tab)?;
    let other = shared(&a);
    let mut other_msg = Message::from("[Image #1]");
    other_msg.images = vec![link(2)];
    a.b.task_mut().unwrap().agents[0].history.push(other_msg);
    key(&mut a, K::BackTab)?;
    let dir = shared(&a);
    assert_ne!(other, dir);
    a.ws.save_board(&a.b)?;
    save(&a.ws.settings_path(), &a.cfg)?;
    a.ws.fixture = false;
    let mut a = App::new(a.ws)?;
    a.ws.fixture = true;
    assert_eq!(shared(&a), dir);
    a.paste(Paste::Text("check the files".into()))?;
    send(&mut a)?;
    assert!(dir.is_dir(), "{}", a.message);
    assert_eq!(fs::read_dir(&dir)?.count(), 2);
    assert_eq!(
        fs::read(dir.join(link(0).path.file_name().unwrap()))?,
        png()
    );
    assert_eq!(
        fs::read(dir.join(link(1).path.file_name().unwrap()))?,
        b"sent text"
    );
    assert!(!other.exists());
    Ok(())
}
#[test]
fn images_in_tasks_reviews_and_free_form_replies() -> Result<()> {
    use cdesk::{
        app::{Choice, Decision},
        request::Request,
    };
    let mut a = fixture()?;
    key(&mut a, K::Char('n'))?;
    a.paste(Paste::Text("  Check this\n".into()))?;
    a.paste(Paste::Images(vec![png()]))?;
    key(&mut a, K::F(3))?;
    let model = a.list()[1].clone();
    a.paste(Paste::Text(model.clone()))?;
    assert_eq!(a.list()[0], "Use Settings");
    key(&mut a, K::Down)?;
    assert_eq!(a.list()[a.menu], model);
    key(&mut a, K::Enter)?;
    send(&mut a)?;
    assert_eq!(a.b.task().unwrap().title, "Check this");
    assert_eq!(
        a.b.agent().unwrap().history[0].text,
        "  Check this\n[Image #1]"
    );
    assert_eq!(a.b.agent().unwrap().history[0].images.len(), 1);
    let mut b = fixture()?;
    let id = b.b.agent().unwrap().id.clone();
    b.questions.push_back(Choice {
        kind: Decision::Reply(id),
        request: Request::from_text("Which error?"),
    });
    key(&mut b, K::Char('o'))?;
    b.paste(Paste::Images(vec![png()]))?;
    send(&mut b)?;
    assert_eq!(b.b.agent().unwrap().history.last().unwrap().images.len(), 1);
    let mut c = fixture()?;
    key(&mut c, K::Char('r'))?;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while c.rev.is_none() {
        c.drain();
        assert!(std::time::Instant::now() < until);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    key(&mut c, K::Char('F'))?;
    c.paste(Paste::Images(vec![png()]))?;
    send(&mut c)?;
    let msg = &c.b.task().unwrap().agents.last().unwrap().history[0];
    assert!(msg.text[msg.images[0].start..].starts_with("[Image #1]"));
    Ok(())
}

#[test]
fn inline_reviews_queue_images_by_thread_and_leave_other_drafts_alone() -> Result<()> {
    let mut a = fixture()?;
    key(&mut a, K::Char('r'))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while a.rev.is_none() {
        a.drain();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    key(&mut a, K::Right)?;
    key(&mut a, K::Right)?;
    key(&mut a, K::Enter)?;
    a.insert("What is this?");
    send(&mut a)?;
    key(&mut a, K::Down)?;
    key(&mut a, K::Enter)?;
    paste_example(&mut a)?;
    send(&mut a)?;
    key(&mut a, K::Enter)?;
    a.insert("One more ");
    a.paste(Paste::Images(vec![png()]))?;
    send(&mut a)?;
    assert_eq!(fs::read_dir(shared(&a))?.count(), 2);
    let uid = a.b.task().unwrap().uid.clone();
    key(&mut a, K::Esc)?;
    key(&mut a, K::Tab)?;
    assert_ne!(a.b.task().unwrap().uid, uid);
    key(&mut a, K::Enter)?;
    a.insert("unrelated draft");
    while !a.live.is_empty() {
        a.drain();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(a.composer().unwrap().input.text, "unrelated draft");
    let agent =
        a.b.find_mut(&uid)
            .unwrap()
            .agents
            .iter()
            .find(|a| a.reviewer)
            .unwrap();
    let user = agent
        .history
        .iter()
        .filter(|m| m.role == "you")
        .collect::<Vec<_>>();
    assert_eq!(user.len(), 2);
    assert_eq!(user[1].images.len(), 2);
    assert!(!user[1].text.contains("unrelated draft"));
    for img in &user[1].images {
        assert!(img.path.is_file() && user[1].text[img.start..].starts_with(&img.label));
    }
    Ok(())
}
#[test]
fn mixed_drop_stages_snapshots_and_preserves_the_draft() -> Result<()> {
    fn settle(a: &mut App) {
        let start = std::time::Instant::now();
        while a.focused_input().unwrap().pasting() {
            a.drain();
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    let temp = tempfile::tempdir()?;
    let note = temp.path().join("check list.md");
    let image = temp.path().join("résumé.png");
    fs::write(&note, "Before")?;
    fs::write(&image, png())?;
    let mut app = fixture()?;
    app.terminal_paste(format!("\"{}\" \"{}\" ", note.display(), image.display()))?;
    app.key(KeyEvent::new(K::Char('!'), M::NONE))?;
    settle(&mut app);
    assert!(app.live.is_empty());
    let input = app.focused_input().unwrap();
    assert_eq!(input.text, "[File #1 check list.md][Image #2]!");
    assert_eq!(input.images.len(), 2);
    let staged = input.images[0].link.path.clone();
    let pic = input.images[1].link.path.clone();
    assert_eq!(fs::read(&pic)?, png());
    fs::write(&note, "After")?;
    assert_eq!(fs::read_to_string(&staged)?, "Before");
    let (_, links) = render(&app)?;
    assert!(links.iter().any(|l| l.file == staged));
    key(&mut app, K::Home)?;
    key(&mut app, K::Delete)?;
    assert!(!staged.exists() && pic.exists());
    key(&mut app, K::Esc)?;
    assert!(!pic.exists());
    key(&mut app, K::Char('n'))?;
    let uri = url::Url::from_file_path(&note).unwrap();
    app.terminal_paste(format!("{uri}\r\n"))?;
    settle(&mut app);
    send(&mut app)?;
    let msg = &app.b.agent().unwrap().history[0];
    assert_eq!(msg.images.len(), 1);
    assert_eq!(fs::read_to_string(&msg.images[0].path)?, "After");
    Ok(())
}

#[test]
fn normal_text_and_non_message_fields_never_attach_files() -> Result<()> {
    let mut a = fixture()?;
    let file = tempfile::NamedTempFile::new()?;
    let path = file.path().display().to_string();
    a.paste(Paste::Text(path.clone()))?;
    a.terminal_paste(format!(" and read {path}"))?;
    let input = a.focused_input().unwrap();
    assert_eq!(input.text, format!("{path} and read {path}"));
    assert!(input.images.is_empty());
    key(&mut a, K::Esc)?;
    key(&mut a, K::Char('N'))?;
    a.terminal_paste(path.clone())?;
    let input = a.focused_input().unwrap();
    assert!(!input.pasting() && input.images.is_empty());
    assert_eq!(input.text, path);
    Ok(())
}

#[test]
fn text_is_never_treated_as_a_hidden_file_upload() -> Result<()> {
    let mut a = fixture()?;
    let snippet = "   fn fixture() {\n\n\t[Image #1] file:///private.png \n}  \n";
    a.paste(Paste::Text(snippet.into()))?;
    assert_eq!(a.composer().unwrap().input.text, snippet);
    assert!(a.composer().unwrap().input.images.is_empty());
    assert!(
        a.paste(Paste::Images(vec![png(), b"fake".to_vec()]))
            .is_err()
    );
    assert!(a.composer().unwrap().input.images.is_empty());
    assert_eq!(fs::read_dir(a.ws.home.join("attachments"))?.count(), 0);
    assert!(render(&a)?.1.is_empty());
    key(&mut a, K::Esc)?;
    key(&mut a, K::Char('o'))?;
    assert!(a.paste(Paste::Images(vec![png()])).is_err());
    assert!(a.form.as_ref().unwrap().input.text.is_empty());
    Ok(())
}

#[cfg(feature = "fixtures")]
fn exercise_provider(claude: bool, steer: bool) -> Result<()> {
    use std::time::{Duration, Instant};
    let root = tempfile::tempdir()?;
    let mut a = fixture()?;
    a.ws.fixture = false;
    a.ws.root = root.path().to_owned();
    let p = &mut a.cfg.providers[0];
    p.cli = env!("CARGO_BIN_EXE_cdesk-fixture").into();
    p.claude = claude;
    p.reset_catalog();
    a.b.task_mut()
        .unwrap()
        .approved
        .push(cdesk::secrets::key_id(p));
    let started = Instant::now();
    let wait = |a: &mut App, reading: bool| {
        while !a.live.is_empty() {
            a.drain();
            if reading
                && a.b
                    .agent()
                    .unwrap()
                    .history
                    .iter()
                    .any(|m| m.role == "monitor")
            {
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "timeout {}",
                a.message
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    if steer {
        a.paste(Paste::Text("monitor".into()))?;
        send(&mut a)?;
        // A direct watch now runs in its own subtask. Steer that live CLI.
        key(&mut a, K::Down)?;
        assert_eq!(
            a.b.agent().unwrap().specialty,
            Some(cdesk::data::Specialty::Monitor)
        );
        wait(&mut a, true);
        assert!(!a.live.is_empty());
    }
    paste_example(&mut a)?;
    send(&mut a)?;
    wait(&mut a, false);
    let agent = a.b.agent().unwrap();
    assert_eq!(fs::read_dir(shared(&a))?.count(), 1);
    let expected = if steer {
        "Steering accepted"
    } else if claude {
        "Claude verified image"
    } else {
        "Codex verified image"
    };
    assert_eq!(agent.history.last().unwrap().text, expected);
    Ok(())
}
#[cfg(feature = "fixtures")]
#[test]
fn cli_image_inputs_and_live_steering() -> Result<()> {
    exercise_provider(false, false)?;
    exercise_provider(false, true)?;
    exercise_provider(true, false)
}
