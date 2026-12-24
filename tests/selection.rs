use anyhow::Result;
use cdesk::{
    app::App,
    clipboard::Paste,
    data::Workspace,
    input::{InputMode, TextInput},
    selection::{Pointer, Surface, Target},
    ui,
};
use crossterm::event::{
    KeyCode as K, KeyEvent, KeyModifiers as M, MouseButton::Left, MouseEvent, MouseEventKind::*,
};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
};
use std::time::{Duration, Instant};

fn fixture() -> Result<App> {
    App::new(Workspace::fixture()?)
}
fn draw(a: &App, width: u16) -> Result<(Surface, Buffer)> {
    let mut term = Terminal::new(TestBackend::new(width, 38))?;
    let mut surface = Surface::default();
    term.draw(|f| ui::draw_surface(f, a, &mut surface))?;
    Ok((surface, term.backend().buffer().clone()))
}
fn find(buf: &Buffer, text: &str) -> (u16, u16) {
    for y in 0..buf.area.height {
        let line = (0..buf.area.width)
            .map(|x| buf[(x, y)].symbol())
            .collect::<String>();
        if let Some(pos) = line.find(text) {
            return (line[..pos].chars().count() as u16, y);
        }
    }
    panic!("Did not find {text}")
}
fn drag(
    a: &mut App,
    surface: &Surface,
    p: &mut Pointer,
    from: (u16, u16),
    to: (u16, u16),
    mods: M,
) -> Option<Target> {
    let event = |kind, (column, row)| MouseEvent {
        kind,
        column,
        row,
        modifiers: mods,
    };
    assert!(p.mouse(event(Down(Left), from), surface, a).is_none());
    if from != to {
        assert!(p.mouse(event(Drag(Left), to), surface, a).is_none());
    }
    p.mouse(event(Up(Left), to), surface, a)
}
fn copied(pointer: &mut Pointer) -> Result<String> {
    let mut text = String::new();
    assert!(pointer.key(KeyEvent::new(K::Char('c'), M::CONTROL), |s| {
        text = s.into();
        Ok(())
    })?);
    assert!(!pointer.key(KeyEvent::new(K::Char('c'), M::CONTROL), |_| unreachable!())?);
    Ok(text)
}

#[test]
fn keyboard_selection_edit_paste_and_masking() -> Result<()> {
    for mode in [InputMode::Line, InputMode::Area] {
        let mut input = TextInput::new(mode, "testé🌎");
        input.edit(KeyEvent::new(K::Left, M::SHIFT));
        input.edit(KeyEvent::new(K::Left, M::SHIFT));
        input.copy(|t| {
            assert_eq!(t, "é🌎");
            Ok(())
        })?;
        input.edit(KeyEvent::new(K::Home, M::SHIFT));
        input.edit(KeyEvent::new(K::Char('a'), M::NONE));
        assert_eq!(input.text, "aé🌎");
        input.edit(KeyEvent::new(K::Char('a'), M::CONTROL));
        input.masked = true;
        assert!(input.copy(|_| unreachable!()).is_err());
        input.masked = false;
        input.read_clipboard(|| Ok(Paste::Text("x\r\ny".into())));
        let start = Instant::now();
        while input.pasting() {
            assert!(start.elapsed() < Duration::from_secs(3));
            input
                .poll_clipboard(std::path::Path::new("."))
                .transpose()?;
            std::thread::yield_now();
        }
        assert_eq!(
            input.text,
            if mode == InputMode::Line {
                "x y"
            } else {
                "x\ny"
            }
        );
        input.edit(KeyEvent::new(K::Char('a'), M::CONTROL));
        input.edit(KeyEvent::new(K::Delete, M::NONE));
        assert!(input.text.is_empty());
    }
    Ok(())
}

#[test]
fn editor_mouse_and_keyboard_share_the_selection() -> Result<()> {
    let mut app = fixture()?;
    app.paste(Paste::Text("start\t漢\n  end!".into()))?;
    let (surface, buf) = draw(&app, 92)?;
    let a = find(&buf, "start");
    let b = find(&buf, "end!");
    let mut p = Pointer::default();
    drag(&mut app, &surface, &mut p, (b.0 + 2, b.1), a, M::NONE);
    let (_, selected) = draw(&app, 92)?;
    assert_eq!(selected[b].bg, Color::Rgb(119, 255, 174));
    let input = app.focused_input().unwrap();
    assert_eq!(&input.text[input.selection().unwrap()], "start\t漢\n  end");
    app.paste(Paste::Text("replacement".into()))?;
    assert_eq!(app.focused_input().unwrap().text, "replacement!");
    app.key(KeyEvent::new(K::Char('a'), M::CONTROL))?;
    app.key(KeyEvent::new(K::Esc, M::NONE))?;
    assert!(app.composer().is_some() && app.focused_input().unwrap().selection().is_none());
    Ok(())
}

#[test]
fn speakers_stay_distinct_across_turns_streams_and_copy() -> Result<()> {
    let mut app = fixture()?;
    let agent = app.b.agent_mut().unwrap();
    agent.history.clear();
    agent.name = "Selene".into();
    agent.post("you", "Check the timer.\n\nStart with **retries**.");
    agent.post("agent", "I found the retry loop.");
    agent.post("monitor", "Two retries observed.");
    agent.post("system", "Worker paused.");
    agent.post("you", "Try the other route.");
    agent.streaming = "Verifying the second route.".into();
    for width in [80, 150] {
        let (surface, buf) = draw(&app, width)?;
        let start = find(&buf, "Check the timer.");
        let end = find(&buf, "Start with retries.");
        let reply = find(&buf, "I found the retry");
        let next = find(&buf, "Try the other route.");
        let live = find(&buf, "Verifying the second");
        let author = |(x, y): (u16, u16), name: &str| {
            let text = (x..x + name.len() as u16)
                .map(|i| buf[(i, y - 1)].symbol())
                .collect::<String>();
            assert_eq!(text, name);
            assert!(buf[(x, y - 1)].modifier.contains(Modifier::BOLD));
        };
        author(start, "You");
        author(reply, "Selene");
        author(find(&buf, "Two retries"), "Monitor");
        author(find(&buf, "Worker paused."), "System");
        author(next, "You");
        author(live, "Selene");
        assert_ne!(buf[start].bg, buf[reply].bg);
        assert_eq!(buf[start].bg, buf[next].bg);
        assert_eq!(buf[live].bg, buf[reply].bg);
        assert_eq!(buf[(live.0, live.1 - 1)].fg, Color::Rgb(93, 248, 145));
        for y in start.1..=end.1 {
            assert_eq!(buf[(start.0 - 2, y)].bg, Color::Rgb(119, 255, 174));
            assert_eq!(buf[(start.0, y)].bg, buf[start].bg);
            assert_eq!(buf[(width - 1, y)].bg, buf[start].bg);
        }
        assert_eq!(buf[(start.0, end.1 + 1)].bg, buf[reply].bg);
        let mut p = Pointer::default();
        drag(
            &mut app,
            &surface,
            &mut p,
            start,
            (reply.0 + 22, reply.1),
            M::NONE,
        );
        let text = copied(&mut p)?;
        assert_eq!(
            text.split_whitespace().collect::<Vec<_>>().join(" "),
            "Check the timer. Start with retries. I found the retry loop."
        );
    }
    Ok(())
}

#[test]
fn clipped_turn_keeps_the_speaker_and_does_not_cover_the_composer() -> Result<()> {
    let mut app = fixture()?;
    app.size = (52, 14);
    let content = (0..20)
        .map(|i| format!("row {i:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut term = Terminal::new(TestBackend::new(52, 14))?;
    for (role, label) in [("you", "You"), ("agent", "Theo")] {
        let agent = app.b.agent_mut().unwrap();
        agent.history.clear();
        agent.post(role, &content);
        app.scroll = 0;
        app.paste(Paste::Text("draft".into()))?;
        for scroll in [0, 5] {
            app.scroll = scroll;
            term.draw(|frame| ui::draw(frame, &app))?;
            let buf = term.backend().buffer();
            let speaker = (34..34 + label.len() as u16)
                .map(|x| buf[(x, 5)].symbol())
                .collect::<String>();
            assert_eq!(speaker, label);
            assert!(buf[(34, 5)].modifier.contains(Modifier::BOLD));
            assert_eq!(find(buf, &format!("row {:02}", 19 - scroll)), (34, 9));
            assert_eq!(find(buf, "draft"), (35, 10));
        }
        app.key(KeyEvent::new(K::Esc, M::NONE))?;
    }
    Ok(())
}

#[test]
fn history_preserves_tabs_and_real_breaks_while_excluding_other_panes() -> Result<()> {
    let mut app = fixture()?;
    let s = "alpha\tone two three four five six seven eight nine ten\n  second\n\n  omega";
    app.b.agent_mut().unwrap().streaming = s.into();
    let (surface, mut buf) = draw(&app, 72)?;
    let start = find(&buf, "alpha");
    let (x, y) = find(&buf, "omega");
    let mut p = Pointer::default();
    drag(&mut app, &surface, &mut p, (x + 4, y), start, M::NONE);
    p.paint(&mut buf);
    assert_eq!(buf[start].bg, Color::Rgb(145, 208, 251));
    assert_eq!(copied(&mut p)?, s);
    Ok(())
}

#[test]
fn ctrl_click_follows_visible_markdown_and_wrapped_urls_only() -> Result<()> {
    let mut app = fixture()?;
    let url = "https://example.org/examples/branch(view)?check=1#tail";
    app.b.agent_mut().unwrap().streaming =
        format!("[Docs]({url}).\n{url}\nfile:///tmp/fixture\nhttps://name:pass@example.org");
    let (surface, buf) = draw(&app, 80)?;
    let mut p = Pointer::default();
    for word in ["Docs", "example.org/", "tail"] {
        let pos = find(&buf, word);
        assert_eq!(buf[pos].fg, Color::Rgb(119, 255, 174));
        assert!(buf[pos].modifier.contains(Modifier::UNDERLINED));
        assert!(drag(&mut app, &surface, &mut p, pos, pos, M::NONE).is_none());
        assert_eq!(
            drag(&mut app, &surface, &mut p, pos, pos, M::CONTROL),
            Some(Target::Web(url.parse()?))
        );
    }
    for word in ["file:///", "name:pass"] {
        let pos = find(&buf, word);
        assert!(drag(&mut app, &surface, &mut p, pos, pos, M::CONTROL).is_none());
    }
    let (x, y) = find(&buf, "Docs");
    assert_eq!(buf[(x + 4, y)].symbol(), ".");
    assert_ne!(buf[(x - 1, y)].symbol(), "[");
    assert!(drag(&mut app, &surface, &mut p, (x, y), (x + 3, y), M::CONTROL).is_none());
    assert_eq!(copied(&mut p)?, "Docs");
    Ok(())
}

#[test]
fn markdown_images_show_only_clickable_titles() -> Result<()> {
    let mut app = fixture()?;
    let path = "project/packages/worker/services/preview-reports/windows/.artifacts/details.png";
    let url = "https://example.org/screen.png";
    let raw = format!(
        "![Dark retro dashboard]({path}) · [Fixture](fixture.html)\n![**Preview**]({url} \"Tooltip\")"
    );
    app.b.agent_mut().unwrap().streaming = raw.clone();
    let (surface, buf) = draw(&app, 100)?;
    let mut pointer = Pointer::default();
    let (x, y) = find(&buf, "Dark retro dashboard · Fixture");
    assert_eq!(buf[(x - 1, y)].symbol(), " ");
    let preview = find(&buf, "Preview");
    assert!(buf[preview].modifier.contains(Modifier::BOLD));
    assert_eq!(buf[(preview.0 + 7, preview.1)].symbol(), " ");
    for (word, target) in [
        ("Dark", Target::Source(path.into(), 1)),
        ("dashboard", Target::Source(path.into(), 1)),
        ("Fixture", Target::Source("fixture.html".into(), 1)),
        ("Preview", Target::Web(url.parse()?)),
    ] {
        let pos = find(&buf, word);
        assert!(buf[pos].modifier.contains(Modifier::UNDERLINED));
        assert_eq!(
            drag(&mut app, &surface, &mut pointer, pos, pos, M::CONTROL),
            Some(target)
        );
    }
    drag(
        &mut app,
        &surface,
        &mut pointer,
        (x, y),
        (x + 19, y),
        M::NONE,
    );
    assert_eq!(copied(&mut pointer)?, "Dark retro dashboard");
    assert_eq!(app.b.agent().unwrap().streaming, raw);
    Ok(())
}

#[test]
fn empty_image_labels_keep_a_click_target_without_exposing_the_path() -> Result<()> {
    let mut app = fixture()?;
    app.b.agent_mut().unwrap().streaming =
        "![](a.png \"Résumé\") · ![](b.png) · [Report](report.html)\n`![Literal](code.png)`".into();
    let (surface, buf) = draw(&app, 100)?;
    let (x, y) = find(&buf, "Résumé · Image · Report");
    find(&buf, "`![Literal](code.png)`");
    let mut pointer = Pointer::default();
    for (offset, name) in [(0, "a.png"), (9, "b.png"), (17, "report.html")] {
        let pos = (x + offset, y);
        assert_eq!(
            drag(&mut app, &surface, &mut pointer, pos, pos, M::CONTROL),
            Some(Target::Source(name.into(), 1))
        );
    }
    Ok(())
}

#[test]
fn agent_tables_align_wrap_and_preserve_copy_and_click_targets() -> Result<()> {
    let mut app = fixture()?;
    let raw = concat!(
        "### Remaining graphics\n\n",
        "| Asset | Design |\n|---|---|\n",
        "| Ferry | Dark silhouette with illuminated windows |\n",
        "| Reflection | [*Inverted, translucent teal ferry*](https://example.org/reflection) |\n",
        "| Landing | **Golden ring** |\n",
        "| Rock | Jagged exposed stone |\n",
        "| Pier | Weathered wooden planks |\n",
        "| Moonlight | Silver ripples |\n",
        "| Whirlpool | Dark spiral |\n",
        "| Bells | Engraved brass directional bells |\n\nAfter the table"
    );
    app.b.agent_mut().unwrap().streaming = raw.into();
    let mut pointer = Pointer::default();
    for width in [142, 70] {
        let (map, buf) = draw(&app, width)?;
        let title = find(&buf, "Remaining graphics");
        assert_eq!(buf[title].fg, Color::Rgb(119, 255, 174));
        assert!(buf[title].modifier.contains(Modifier::BOLD));
        assert_eq!(buf[(title.0 - 1, title.1)].symbol(), " ");
        let header = find(&buf, "Asset");
        let design = find(&buf, "Design");
        let first = find(&buf, "Ferry");
        let row = find(&buf, "Reflection");
        assert_eq!(header.0, first.0);
        assert_eq!(row.0, first.0);
        assert_eq!(header.1 + 1, first.1);
        assert_ne!(buf[header].bg, buf[first].bg);
        assert!(buf[header].modifier.contains(Modifier::BOLD));
        for word in ["Dark", "Inverted,", "Golden ring", "Engraved"] {
            assert_eq!(find(&buf, word).0, design.0);
        }
        let end = find(&buf, "ferry");
        if width == 70 {
            assert!(end.1 > row.1);
            assert!(find(&buf, "windows").1 > first.1);
        }
        assert!(
            buf[end]
                .modifier
                .contains(Modifier::ITALIC | Modifier::UNDERLINED)
        );
        assert!(
            buf[find(&buf, "Golden ring")]
                .modifier
                .contains(Modifier::BOLD)
        );
        let target = drag(&mut app, &map, &mut pointer, end, end, M::CONTROL);
        assert_eq!(
            target,
            Some(Target::Web("https://example.org/reflection".parse()?))
        );
        drag(
            &mut app,
            &map,
            &mut pointer,
            row,
            (row.0 + 9, row.1),
            M::NONE,
        );
        assert_eq!(copied(&mut pointer)?, "Reflection");
        find(&buf, "After the table");
    }
    assert_eq!(app.b.agent().unwrap().streaming, raw);
    Ok(())
}
#[test]
fn a_stacked_fixture_table_is_scrollable_at_minimum_size() -> Result<()> {
    let mut app = fixture()?;
    app.size = (52, 14);
    let limit = app.history_limit();
    assert!(limit > 10);
    let mut lines = Vec::new();
    let mut terminal = Terminal::new(TestBackend::new(52, 14))?;
    for scroll in 0..=limit {
        app.scroll = scroll;
        terminal.draw(|f| ui::draw(f, &app))?;
        let buf = terminal.backend().buffer();
        for y in 5..12 {
            lines.push((32..52).map(|x| buf[(x, y)].symbol()).collect::<String>());
        }
    }
    let text = lines.join("\n");
    for s in [
        "Check",
        "Payments",
        "Result",
        "Tests",
        "Worker",
        "deliveries",
        "16",
    ] {
        assert!(text.contains(s), "{s}");
    }
    assert!(!text.contains("| ---"));
    Ok(())
}
#[test]
fn standalone_heading_hides_opening_and_closing_hashes_only_in_the_reader() -> Result<()> {
    let mut app = fixture()?;
    let raw = "### Remaining graphics ###";
    app.b.agent_mut().unwrap().streaming = raw.into();
    app.paste(Paste::Text(raw.into()))?;
    let (_, buf) = draw(&app, 120)?;
    let rendered = buf.content().iter().map(|c| c.symbol()).collect::<String>();
    assert_eq!(rendered.matches("###").count(), 2);
    let title = find(&buf, "Remaining graphics");
    let draft = find(&buf, raw);
    assert_ne!(title.1, draft.1);
    assert_eq!(buf[title].fg, Color::Rgb(119, 255, 174));
    assert!(buf[title].modifier.contains(Modifier::BOLD));
    assert_eq!(app.focused_input().unwrap().text, raw);
    Ok(())
}
#[test]
fn headings_hide_markers_and_keep_their_color_across_links_and_wraps() -> Result<()> {
    let mut app = fixture()?;
    let raw = concat!(
        "# Overview\n## Design\n### A *long* heading with [documentation](https://example.org/docs) and **details** ###\n",
        "#### An issue #42\n##### Why C#\n###### Last level\n",
        "Normal text #42\n\nUnderlined\n==========\n\nAnother title\n---\n\n",
        "~~~md\n### literal\n~~~\n#hashtag\n"
    );
    app.b.agent_mut().unwrap().streaming = raw.into();
    let (map, buf) = draw(&app, 74)?;
    let mut p = Pointer::default();
    for heading in [
        "Overview",
        "Design",
        "A long",
        "details",
        "An issue #42",
        "Why C#",
        "Last level",
        "Underlined",
        "Another title",
    ] {
        let (x, y) = find(&buf, heading);
        assert_ne!(buf[(x - 1, y)].symbol(), "#");
        for i in x..x + heading.len() as u16 {
            assert_eq!(buf[(i, y)].fg, Color::Rgb(119, 255, 174), "{heading}");
            assert!(buf[(i, y)].modifier.contains(Modifier::BOLD), "{heading}");
        }
    }
    let start = find(&buf, "A long");
    let end = find(&buf, "details");
    assert!(end.1 > start.1);
    assert!(buf[find(&buf, "long")].modifier.contains(Modifier::ITALIC));
    let pos = find(&buf, "documentation");
    assert!(
        buf[pos]
            .modifier
            .contains(Modifier::BOLD | Modifier::UNDERLINED)
    );
    assert_eq!(
        drag(&mut app, &map, &mut p, pos, pos, M::CONTROL),
        Some(Target::Web("https://example.org/docs".parse()?))
    );
    drag(&mut app, &map, &mut p, start, (end.0 + 6, end.1), M::NONE);
    assert_eq!(
        copied(&mut p)?,
        "A long heading with documentation and details"
    );
    for s in ["Normal text #42", "### literal", "#hashtag"] {
        assert!(!buf[find(&buf, s)].modifier.contains(Modifier::BOLD));
    }
    assert_eq!(app.b.agent().unwrap().streaming, raw);
    Ok(())
}
#[test]
fn markdown_emphasis_renders_and_copies_without_delimiters() -> Result<()> {
    let mut app = fixture()?;
    let raw = "It's called **A Test Report**. *The echo* follows.\n__Bold again__ and _italic again_ and ***combined***.\n**A long thought with *nested words* inside the emphasis**";
    app.b.agent_mut().unwrap().streaming = raw.into();
    let (map, buf) = draw(&app, 142)?;
    let both = Modifier::BOLD | Modifier::ITALIC;
    for (s, style) in [
        ("A Test Report", Modifier::BOLD),
        ("The echo", Modifier::ITALIC),
        ("Bold again", Modifier::BOLD),
        ("italic again", Modifier::ITALIC),
        ("combined", both),
        ("nested words", both),
        ("inside the emphasis", Modifier::BOLD),
        ("follows.", Modifier::empty()),
    ] {
        let (x, y) = find(&buf, s);
        for col in x..x + s.len() as u16 {
            assert_eq!(buf[(col, y)].modifier & both, style, "{s}");
        }
    }
    let (x, y) = find(&buf, "A Test Report.");
    let mut p = Pointer::default();
    drag(&mut app, &map, &mut p, (x, y), (x + 12, y), M::NONE);
    assert_eq!(copied(&mut p)?, "A Test Report");
    assert_eq!(app.b.agent().unwrap().streaming, raw);
    Ok(())
}
#[test]
fn plan_preserves_code_and_renders_emphasis_after_scrolling() -> Result<()> {
    let mut app = fixture()?;
    app.screen = cdesk::app::Screen::Plan;
    app.doc = "# Title\r\n**Ship** _later_\r\n```\r\n**literal**\r\n```".into();
    let (_, preview) = draw(&app, 100)?;
    let pos = find(&preview, "Title");
    assert_eq!(preview[pos].fg, Color::Rgb(119, 255, 174));
    assert!(preview[pos].modifier.contains(Modifier::BOLD));
    app.scroll = 1;
    let (_, buf) = draw(&app, 100)?;
    assert!(buf[find(&buf, "Ship")].modifier.contains(Modifier::BOLD));
    assert!(buf[find(&buf, "later")].modifier.contains(Modifier::ITALIC));
    find(&buf, "**literal**");
    assert!(app.doc.contains("**Ship**"));
    Ok(())
}
#[test]
fn code_partial_streams_and_drafts_keep_their_stars() -> Result<()> {
    let mut app = fixture()?;
    app.b.agent_mut().unwrap().streaming = "Use `**literal**` or order_worker_id.\n```rust\nlet raw = \"*exact*\";\n```\n* list\nStill **streaming".into();
    app.paste(Paste::Text("Draft **title** and *word*".into()))?;
    let (_, buf) = draw(&app, 116)?;
    for s in [
        "**literal**",
        "order_worker_id",
        "*exact*",
        "* list",
        "**streaming",
        "Draft **title** and *word*",
    ] {
        let pos = find(&buf, s);
        assert!(
            !buf[pos]
                .modifier
                .intersects(Modifier::BOLD | Modifier::ITALIC)
        );
    }
    app.b.agent_mut().unwrap().streaming.push_str("**");
    let (_, buf) = draw(&app, 116)?;
    assert!(
        buf[find(&buf, "streaming")]
            .modifier
            .contains(Modifier::BOLD)
    );
    Ok(())
}
#[test]
fn wrapped_markdown_labels_keep_targets_and_attachment_offsets() -> Result<()> {
    use cdesk::data::{ImageLink, Message};
    let mut app = fixture()?;
    let label = "A very long title for the documentation with a wrapped ending";
    let dest = "https://example.org/a(b)?ref=3";
    let source = format!(
        "**[*{label}*]({dest})**\n[**Source**](order-worker/src/dispatch.rs:61) [Image #1]"
    );
    let path = app.ws.home.join("attachments/image-fixture.png");
    app.b.agent_mut().unwrap().history.push(Message {
        role: "agent".into(),
        text: source.clone(),
        images: vec![ImageLink {
            start: source.find("[Image #1]").unwrap(),
            label: "[Image #1]".into(),
            path: path.clone(),
            mime: "image/png".into(),
            filename: None,
        }],
    });
    let (map, buf) = draw(&app, 78)?;
    let mut pointer = Pointer::default();
    let click = |word: &str, a: &mut App, p: &mut Pointer| {
        let pos = find(&buf, word);
        drag(a, &map, p, pos, pos, M::CONTROL)
    };
    for word in ["very long", "ending"] {
        let cell = &buf[find(&buf, word)];
        assert!(
            cell.modifier
                .contains(Modifier::BOLD | Modifier::ITALIC | Modifier::UNDERLINED)
        );
        assert_eq!(cell.fg, Color::Rgb(119, 255, 174));
        assert_eq!(
            click(word, &mut app, &mut pointer),
            Some(Target::Web(dest.parse()?))
        );
    }
    assert_eq!(
        click("Source", &mut app, &mut pointer),
        Some(Target::Source("order-worker/src/dispatch.rs".into(), 61))
    );
    assert_eq!(
        click("[Image #1]", &mut app, &mut pointer),
        Some(Target::Image(path))
    );
    assert_eq!(app.b.agent().unwrap().history.last().unwrap().text, source);
    Ok(())
}
#[test]
fn hovering_reveals_markdown_destination_and_clears_on_leave() -> Result<()> {
    let mut app = fixture()?;
    let (surface, mut buf) = draw(&app, 120)?;
    let text = buf.content().iter().map(|c| c.symbol()).collect::<String>();
    assert!(!text.contains("docs.stripe.com"));
    let (x, y) = find(&buf, "Idempotent requests");
    let bg = buf[(x, y)].bg;
    let mut p = Pointer::default();
    let motion = |column| MouseEvent {
        column,
        row: y,
        kind: Moved,
        modifiers: M::NONE,
    };
    assert!(p.mouse(motion(x), &surface, &mut app).is_none());
    assert!(p.paint_hover(&surface, &mut buf));
    assert_ne!(buf[(x, y)].bg, bg);
    find(&buf, "https://docs.stripe.com/api/idempotent_requests");
    p.mouse(motion(0), &surface, &mut app);
    assert!(!p.paint_hover(&surface, &mut buf));
    Ok(())
}
#[test]
#[cfg(all(windows, feature = "fixtures"))]
fn windows_build_link_requires_confirmation_and_preserves_the_draft() -> Result<()> {
    let mut app = fixture()?;
    let dir = app
        .ws
        .task_dir(&app.b.task().unwrap().uid)
        .join("work/sample-client/dist/windows");
    std::fs::create_dir_all(&dir)?;
    let program = dir.join("sample-client.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_cdesk-fixture"), &program)?;
    std::fs::write(dir.join("check-program-launch"), "")?;
    let started = dir.join("program-started");
    let agent = app.b.agent_mut().unwrap();
    agent.history.clear();
    agent.post(
        "agent",
        "[Windows executable](./sample-client/dist/windows/sample-client.exe)",
    );
    app.paste(Paste::Text("Unsent message".into()))?;
    let (surface, buf) = draw(&app, 110)?;
    let pos = find(&buf, "Windows executable");
    let mut p = Pointer::default();
    assert!(drag(&mut app, &surface, &mut p, pos, pos, M::NONE).is_none());
    let target = drag(&mut app, &surface, &mut p, pos, pos, M::CONTROL).unwrap();
    assert!(
        target.follow(&mut app).is_err(),
        "Fixture must not launch local builds"
    );
    app.ws.fixture = false;
    target.follow(&mut app)?;
    assert!(app.focused_input().is_none());
    for width in [52, 110] {
        let (_, buf) = draw(&app, width)?;
        for label in [
            "Run this Windows program?",
            "[Y] Run",
            "[F] Show in Explorer",
            "[Esc] Cancel",
        ] {
            find(&buf, label);
        }
        let screen = buf.content().iter().map(|c| c.symbol()).collect::<String>();
        assert!(screen.replace(' ', "").contains("sample-client.exe"));
    }
    app.key(KeyEvent::new(K::Enter, M::NONE))?;
    assert!(app.file_view.is_some());
    app.key(KeyEvent::new(K::Esc, M::NONE))?;
    assert_eq!(app.focused_input().unwrap().text, "Unsent message");
    assert!(!started.exists());

    target.follow(&mut app)?;
    std::fs::write(&program, "a different build")?;
    let err = app.key(KeyEvent::new(K::Char('y'), M::NONE)).unwrap_err();
    assert!(err.to_string().contains("changed"), "{err}");
    assert!(app.file_view.is_none());
    assert!(!started.exists());

    std::fs::copy(env!("CARGO_BIN_EXE_cdesk-fixture"), &program)?;
    target.follow(&mut app)?;
    app.key(KeyEvent::new(K::Char('Y'), M::SHIFT))?;
    let start = Instant::now();
    while !started.is_file() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        started.is_file(),
        "Expected the app to start in its build folder"
    );
    assert_eq!(app.focused_input().unwrap().text, "Unsent message");
    assert!(app.file_view.is_none());
    Ok(())
}

#[test]
fn ctrl_click_recovered_report_opens_the_complete_task_copy() -> Result<()> {
    use cdesk::data::{Agent, Model, Specialty, save};
    let mut old = fixture()?;
    let task = old.b.task_mut().unwrap();
    let prefix = "word ".repeat(480);
    let full = format!("{prefix}final observation");
    task.agents[0].post("Recovery", format!("{prefix}…"));
    let mut child = Agent::new("Renamed", Model::default());
    child.specialty = Some(Specialty::Test);
    child.post("agent", &full);
    task.agents.push(child);
    old.ws.save_board(&old.b)?;
    save(&old.ws.settings_path(), &old.cfg)?;
    old.ws.fixture = false;
    let mut app = App::new(old.ws)?;
    let (surface, buf) = draw(&app, 110)?;
    let pos = find(&buf, "Full report");
    let mut p = Pointer::default();
    drag(&mut app, &surface, &mut p, pos, pos, M::CONTROL)
        .unwrap()
        .follow(&mut app)?;
    assert_eq!(app.file_view.as_ref().unwrap().lines[0], full);
    Ok(())
}

#[test]
fn fixture_links_open_the_expected_task_sources_and_keep_the_draft() -> Result<()> {
    let mut app = fixture()?;
    app.paste(Paste::Text("Still typing".into()))?;
    let (surface, buf) = draw(&app, 110)?;
    let mut p = Pointer::default();
    for (label, expected) in [
        ("checkout-web/src/checkout.ts:61", "cart.paymentKey"),
        ("payments-api/payments/charge.py:61", "find_charge(key)"),
        ("order-worker/src/dispatch.rs:61", "queue.send_once"),
    ] {
        let pos = find(&buf, label);
        assert!(buf[pos].modifier.contains(Modifier::UNDERLINED));
        assert!(drag(&mut app, &surface, &mut p, pos, pos, M::NONE).is_none());
        drag(&mut app, &surface, &mut p, pos, pos, M::CONTROL)
            .unwrap()
            .follow(&mut app)?;
        let view = app.file_view.as_ref().unwrap();
        assert_eq!(view.line, 60);
        assert!(view.lines[view.line].contains(expected));
        let (_, preview) = draw(&app, 110)?;
        find(&preview, expected);
        app.key(KeyEvent::new(K::Esc, M::NONE))?;
        assert_eq!(app.focused_input().unwrap().text, "Still typing");
    }
    for (label, domain) in [
        ("Idempotent requests", "docs.stripe.com"),
        ("developer.mozilla.org", "developer.mozilla.org"),
    ] {
        let pos = find(&buf, label);
        let Some(Target::Web(url)) = drag(&mut app, &surface, &mut p, pos, pos, M::CONTROL) else {
            panic!("Missing URL")
        };
        assert_eq!(url.host_str(), Some(domain));
    }
    let outside = tempfile::NamedTempFile::new()?;
    assert!(
        Target::Source(outside.path().into(), 1)
            .follow(&mut app)
            .is_err()
    );
    assert!(
        Target::Source("../other.rs".into(), 1)
            .follow(&mut app)
            .is_err()
    );
    Ok(())
}

#[test]
fn ctrl_click_opens_registered_image_labels_only() -> Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let mut app = fixture()?;
    let bytes = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=")?;
    app.paste(Paste::Images(vec![bytes]))?;
    app.paste(Paste::Text(" [Image #2]".into()))?;
    let (surface, buf) = draw(&app, 100)?;
    let mut p = Pointer::default();
    let pos = find(&buf, "[Image #1]");
    let path = app.focused_input().unwrap().images[0].link.path.clone();
    assert_eq!(
        drag(&mut app, &surface, &mut p, pos, pos, M::CONTROL),
        Some(Target::Image(path))
    );
    let fake = find(&buf, "[Image #2]");
    assert!(drag(&mut app, &surface, &mut p, fake, fake, M::CONTROL).is_none());
    Ok(())
}

#[test]
fn prepr_copy_leaves_the_opposite_column_and_line_numbers_out() -> Result<()> {
    let mut app = fixture()?;
    app.key(KeyEvent::new(K::Char('r'), M::NONE))?;
    let start = Instant::now();
    while app.rev.is_none() {
        app.drain();
        assert!(start.elapsed() < Duration::from_secs(8));
        std::thread::sleep(Duration::from_millis(10));
    }
    let (surface, buf) = draw(&app, 160)?;
    let a = find(&buf, "const key");
    let (x, y) = find(&buf, "charge(cart.total, key);");
    let mut p = Pointer::default();
    drag(&mut app, &surface, &mut p, a, (x + 23, y), M::NONE);
    assert_eq!(
        copied(&mut p)?,
        "const key = cart.paymentKey;\nreturn charge(cart.total, key);"
    );
    let (x, y) = find(&buf, "return charge(cart.total);");
    drag(&mut app, &surface, &mut p, (x, y), (x + 25, y), M::NONE);
    assert_eq!(copied(&mut p)?, "return charge(cart.total);");
    for k in [K::Right, K::Right, K::Enter] {
        app.key(KeyEvent::new(k, M::NONE))?;
    }
    let body =
        "Check the failure handling and the retry policy in this example please\nmore details";
    app.insert("**Check the failure handling** and the retry policy in this example please\n*more details*");
    app.key(KeyEvent::new(K::Enter, M::ALT))?;
    let (surface, buf) = draw(&app, 88)?;
    let a = find(&buf, "Check the");
    let (x, y) = find(&buf, "more details");
    assert!(buf[a].modifier.contains(Modifier::BOLD));
    assert!(buf[(x, y)].modifier.contains(Modifier::ITALIC));
    drag(&mut app, &surface, &mut p, a, (x + 11, y), M::NONE);
    assert_eq!(copied(&mut p)?, body);
    Ok(())
}
