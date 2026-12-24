use anyhow::{Context, Result, bail, ensure};
use cdesk::{
    app::{App, External, Screen},
    data::{State, Workspace},
    engine::Control,
    metrics::Sampler,
    selection::{Pointer, Surface},
    ui, vcs,
};
use crossterm::{
    cursor::{Hide, Show},
    event::{
        DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
        Event, KeyCode, KeyEventKind, MouseEventKind,
    },
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen, SetTitle},
};
use ratatui::{
    Terminal,
    backend::{Backend, CrosstermBackend},
    buffer::{Buffer, Cell},
    layout::Rect,
};
use std::{
    env,
    io::{self, IsTerminal, Write},
    path::PathBuf,
    process::Command,
    time::{Duration, Instant},
};
use unicode_width::UnicodeWidthStr;

mod terminal_appearance;
#[cfg(windows)]
mod windows_install;

struct Tty;
impl Tty {
    fn enter() -> Result<Self> {
        terminal::enable_raw_mode()?;
        let guard = Self;
        execute!(
            io::stdout(),
            EnterAlternateScreen,
            Hide,
            EnableMouseCapture,
            EnableBracketedPaste,
            SetTitle("cdesk Rust")
        )?;
        Ok(guard)
    }
}
impl Drop for Tty {
    fn drop(&mut self) {
        let _ = io::stdout().write_all(b"\x1b]22;\x1b\\");
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            DisableMouseCapture,
            Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}
fn external(ext: External) -> Result<()> {
    let mut cmd = match ext {
        External::Login(cli, claude, home) => cdesk::setup::login_command(&cli, claude, &home),
        External::Shell(dir) => {
            let mut cmd = Command::new(if cfg!(windows) {
                "powershell.exe".into()
            } else {
                env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into())
            });
            cmd.current_dir(dir);
            cmd
        }
        External::Editor(path, n) => {
            let exe = env::var_os("VISUAL")
                .or_else(|| env::var_os("EDITOR"))
                .unwrap_or_else(|| {
                    if cfg!(windows) {
                        "nvim".into()
                    } else {
                        "vi".into()
                    }
                });
            let mut cmd = Command::new(&exe);
            if exe.to_string_lossy().contains("vi") {
                cmd.arg(format!("+{n}"));
            }
            cmd.arg(path);
            cmd
        }
    };
    let status = cmd.status().context("Opening terminal program")?;
    ensure!(status.success(), "Program exited with {status}");
    Ok(())
}
// Keep escape sequences out of the layout buffer. Replay only the link
// cells (including their selection/hover colors) when something changed.
#[derive(PartialEq)]
struct NativeLink {
    area: Rect,
    uri: url::Url,
    cells: Vec<Cell>,
}
fn draw_cells(out: &mut impl Write, area: Rect, buf: &Buffer) -> io::Result<()> {
    let mut x = buf.area.left();
    let row = std::iter::from_fn(|| {
        while x < area.right() {
            let at = x;
            let cell = &buf[(x, area.y)];
            x = x.saturating_add(cell.symbol().width().max(1) as u16);
            if at >= area.x {
                return Some((at, area.y, cell));
            }
        }
        None
    });
    CrosstermBackend::new(out).draw(row)
}
fn write_links(
    out: &mut impl Write,
    home: &std::path::Path,
    map: &Surface,
    buf: &Buffer,
    previous: &mut Vec<NativeLink>,
) -> io::Result<()> {
    let current = map
        .native_links(home)
        .filter_map(|(area, uri)| {
            if !buf.area.contains(area.as_position()) || area.right() > buf.area.right() {
                return None;
            }
            let cells = (area.left()..area.right())
                .map(|x| buf[(x, area.y)].clone())
                .collect();
            Some(NativeLink { area, uri, cells })
        })
        .collect::<Vec<_>>();
    if *previous == current {
        return Ok(());
    }
    // A link can disappear while its label stays identical on screen.
    for old in previous.iter() {
        let area = old.area.intersection(buf.area);
        if !area.is_empty() && !current.iter().any(|s| s.area == area) {
            draw_cells(out, area, buf)?;
        }
    }
    for link in &current {
        write!(out, "\x1b]8;;{}\x1b\\", link.uri)?;
        draw_cells(out, link.area, buf)?;
        write!(out, "\x1b]8;;\x1b\\")?;
    }
    *previous = current;
    out.flush()
}
#[test]
fn attachment_links_are_escaped_local_urls() {
    let root = tempfile::tempdir().unwrap();
    let mut output = Vec::new();
    let mut map = Surface::default();
    map.links.push(ui::VisibleLink {
        x: 2,
        y: 3,
        label: "[Image #1]".into(),
        file: root.path().join("attachments").join("image-test file.png"),
        field: false,
    });
    let mut buf = Buffer::empty(Rect::new(0, 0, 32, 5));
    buf.set_string(2, 3, "[Image #1]", ratatui::style::Style::new());
    let mut prev = Vec::new();
    write_links(&mut output, root.path(), &map, &buf, &mut prev).unwrap();
    let ansi = String::from_utf8(output).unwrap();
    assert!(
        ansi.contains("\x1b]8;;file:///")
            && ansi.contains("image-test%20file.png\x1b\\")
            && ansi.contains("[Image #1]")
    );
    map.links[0].file = root.path().join("image-outside.png");
    let mut outside = Vec::new();
    write_links(&mut outside, root.path(), &map, &buf, &mut prev).unwrap();
    assert!(prev.is_empty());
    assert!(!String::from_utf8(outside).unwrap().contains("\x1b]8;;"));
}
fn interact(app: &mut App) -> Result<()> {
    ensure!(
        io::stdout().is_terminal() && io::stdin().is_terminal(),
        "Open cdesk in an interactive terminal"
    );
    // Direct Windows launches can inherit NO_COLOR from a task runner and
    // bypass cdesk.cmd. The interactive board uses backgrounds for focus.
    #[cfg(windows)]
    crossterm::style::force_color_output(true);
    let mut appearance = terminal_appearance::Live::new(app);
    let sampler = Sampler::start();
    let mut tty = Tty::enter()?;
    let mut term = Terminal::new(CrosstermBackend::new(io::stdout()))?;
    let mut last_links = Vec::new();
    let mut hand = false;
    let mut surface = Surface::default();
    let mut pointer = Pointer::default();
    let mut events = cdesk::drops::TerminalEvents::default();
    let mut tick = Instant::now();
    let (w, h) = terminal::size()?;
    app.size = (w, h);
    if w < 118
        && let Some(r) = &mut app.rev
    {
        r.mode(1)
    }
    while !app.exit {
        app.drain();
        if let Ok(samples) = sampler.rx.try_recv() {
            app.graphs.update(samples);
            app.refresh_weekly();
            app.dirty = true;
        }
        if tick.elapsed() >= Duration::from_millis(125) {
            tick = Instant::now();
            app.tick = app.tick.wrapping_add(1);
            if app.background > 0
                || app.voice.active()
                || app.shipping.as_ref().is_some_and(|s| s.busy())
                || (!app.live.is_empty() && matches!(app.screen, Screen::Review | Screen::Home))
            {
                app.dirty = true;
            }
        }
        if let Some(action) = app.external.take() {
            let login = matches!(action, External::Login(..));
            pointer.clear();
            drop(tty);
            let result = external(action);
            tty = Tty::enter()?;
            term.clear()?;
            last_links.clear();
            hand = false;
            app.dirty = true;
            if login {
                app.login_finished(result);
                continue;
            }
            app.message = result.err().map_or_else(
                || "Returned to cdesk. Shift+R in PrePR captures new changes.".into(),
                |e| format!("{e:#}"),
            );
        }
        if app.dirty {
            appearance.sync(app);
            let mut hovering = false;
            let frame = term.draw(|f| {
                hovering = ui::draw_interactive(f, app, &mut surface, Some(&pointer));
            })?;
            let mut out = io::stdout().lock();
            write_links(
                &mut out,
                &app.ws.home,
                &surface,
                frame.buffer,
                &mut last_links,
            )?;
            if hand != hovering {
                hand = hovering;
                write!(out, "\x1b]22;{}\x1b\\", if hand { "pointer" } else { "" })?;
                out.flush()?;
            }
            app.dirty = false;
        }
        let timeout = if app.live.is_empty() && app.background == 0 && !app.voice.active() {
            160
        } else {
            32
        };
        if !events.ready(Duration::from_millis(timeout))? {
            continue;
        }
        for _ in 0..32 {
            match events.read(app.accepts_drop())? {
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    app.dirty = true;
                    let result = pointer
                        .key(key, cdesk::clipboard::write)
                        .and_then(|handled| {
                            if !handled {
                                return app.key(key);
                            }
                            if key.code != KeyCode::Esc {
                                app.message = "Copied".into();
                            }
                            Ok(())
                        });
                    if let Err(e) = result {
                        app.message = format!("{e:#}");
                    }
                }
                Event::Paste(text) => {
                    pointer.clear();
                    if let Err(e) = app.terminal_paste(text) {
                        app.message = e.to_string();
                        app.dirty = true;
                    }
                }
                Event::Resize(w, h) => {
                    pointer.clear();
                    surface = Surface::default();
                    last_links.clear();
                    app.size = (w, h);
                    app.dirty = true
                }
                Event::Mouse(mouse)
                    if matches!(
                        mouse.kind,
                        MouseEventKind::Moved
                            | MouseEventKind::Down(_)
                            | MouseEventKind::Drag(_)
                            | MouseEventKind::Up(_)
                    ) =>
                {
                    if let Some(link) = pointer.mouse(mouse, &surface, app)
                        && let Err(e) = link.follow(app)
                    {
                        app.message = format!("{e:#}");
                    }
                }
                Event::Mouse(mouse)
                    if app.shipping.is_none()
                        && (app.file_view.is_some()
                            || app.composer().is_some()
                            || (app.form.is_none() && app.questions.is_empty())) =>
                {
                    let delta = match mouse.kind {
                        MouseEventKind::ScrollUp => -3,
                        MouseEventKind::ScrollDown => 3,
                        _ => 0,
                    };
                    if delta != 0 {
                        pointer.clear();
                        if let Some(view) = &mut app.file_view {
                            view.step(delta);
                        } else if app.screen == Screen::Review
                            && let Some(r) = app.rev.as_mut()
                        {
                            if mouse.column < (app.size.0 / 4).clamp(18, 42) {
                                r.choose(r.pos.saturating_add_signed(delta))?
                            } else {
                                r.doc.step(delta)
                            }
                        } else if app.screen == Screen::Home {
                            app.scroll = app
                                .scroll
                                .saturating_add_signed(-delta)
                                .min(app.history_limit())
                        }
                        app.dirty = true
                    }
                }
                _ => {}
            }
            if app.exit || app.external.is_some() || !events.ready(Duration::ZERO)? {
                break;
            }
        }
    }
    Ok(())
}
fn main() -> Result<()> {
    let mut args = env::args_os().skip(1).peekable();
    #[cfg(windows)]
    if args.len() == 1 {
        match args.peek().and_then(|s| s.to_str()) {
            Some("--setup-terminal") => return windows_install::run(false),
            Some("--prepare-terminal") => return windows_install::appearance::prepare(),
            Some("--check-terminal") => return windows_install::run(true),
            _ => {}
        }
    }
    let mut root = None;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("_repo_tools") => {
                return vcs::serve(&PathBuf::from(args.next().context("Missing catalog")?));
            }
            Some("--workspace") => {
                root = Some(PathBuf::from(
                    args.next().context("Missing workspace folder")?,
                ))
            }
            Some("--version" | "-V") => {
                println!("cdesk {} (Rust)", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            Some("--help" | "-h") => {
                #[cfg(windows)]
                println!(
                    "cdesk --setup-terminal | --check-terminal    Set up Windows Terminal or check without writing"
                );
                #[cfg(target_os = "linux")]
                println!("Run cdesk-setup to configure GNOME or cdesk-setup --check to inspect.");
                println!(
                    "cdesk [--workspace FOLDER]\n\
                     cdesk opens the current folder or the folder given by --workspace.\n\
                     It searches that folder for repositories and saves .cdesk-rust/workspace.json there.\n\
                     Esc opens the menu. Ctrl+C copies selected text or exits from the board."
                );
                return Ok(());
            }
            _ => bail!("Unknown argument. Run cdesk --help"),
        }
    }
    let mut app = App::new(Workspace::open(root)?)?;
    let result = interact(&mut app);
    for tx in app.live.values() {
        let _ = tx.send(Control::Stop);
    }
    let start = Instant::now();
    while !app.live.is_empty() && start.elapsed() < Duration::from_secs(2) {
        app.drain();
        std::thread::sleep(Duration::from_millis(20))
    }
    for p in &mut app.b.projects {
        for t in &mut p.tasks {
            for a in &mut t.agents {
                if matches!(a.status, State::Running) || app.live.contains_key(&a.id) {
                    a.status = State::Interrupted
                }
            }
        }
    }
    app.save()?;
    result
}
