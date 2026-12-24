use crate::{
    app::*,
    appearance::{COLOR_ROW, FONT_ROW, Font, Scheme},
    data::*,
    input::{InputMode, TextInput},
    markdown::{Markup, display_text, emphasis},
    review::{Review, Row},
    selection::{Group, Surface},
    setup::Stage,
};
use Color::Rgb;
use ratatui::{
    prelude::*,
    widgets::{Block, Clear, Paragraph, Wrap},
};
use regex::Regex;
use std::collections::VecDeque;
use std::sync::LazyLock;
use unicode_width::UnicodeWidthStr;
mod connections;
mod submission;
const INK: Color = Rgb(239, 245, 252);
const DIM: Color = Rgb(175, 193, 211);
const GREY: Color = Rgb(194, 200, 211);
const BG: Color = Rgb(17, 23, 31);
const USER_MESSAGE: Color = Rgb(27, 49, 73);
pub(crate) const SIDE: Color = Rgb(24, 33, 44);
const REVIEW_USER: Color = Rgb(32, 45, 64);
const REVIEW_AGENT: Color = Rgb(24, 53, 55);
const BAR: Color = Rgb(12, 18, 26);
pub(crate) const SELECT: Color = Rgb(36, 61, 82);
pub(crate) const BLUE: Color = Rgb(132, 204, 255);
const MINT: Color = Rgb(132, 233, 185);
const GOLD: Color = Rgb(255, 211, 119);
const PINK: Color = Rgb(255, 151, 192);
const LILAC: Color = Rgb(205, 178, 255);
const RED: Color = Rgb(255, 152, 145);
const TEAL: Color = Rgb(103, 223, 226);
const PALETTE: [Color; 8] = [DIM, BLUE, MINT, GOLD, LILAC, PINK, RED, TEAL];
const DOTS: [&str; 9] = [" ", "⠁", "⠃", "⠇", "⠏", "⠟", "⠿", "⡿", "⣿"];
const MODES: [&str; 3] = ["Side by side", "Unified", "Raw"];
fn safe(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
fn clip(s: &str, n: usize) -> String {
    if n == 0 {
        return String::new();
    }
    if s.width() <= n {
        return safe(s);
    }
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        w += unicode_width::UnicodeWidthChar::width(c).unwrap_or(1);
        if w >= n {
            break;
        }
        out.push(c)
    }
    safe(&out) + "…"
}
fn tail(s: &str, n: usize) -> String {
    if s.width() <= n {
        return safe(s);
    }
    let mut w = 0;
    let mut offset = s.len();
    for (i, c) in s.char_indices().rev() {
        w += unicode_width::UnicodeWidthChar::width(c).unwrap_or(1);
        if w >= n {
            break;
        }
        offset = i
    }
    format!("…{}", safe(&s[offset..]))
}
fn compact(count: Option<u64>) -> String {
    let Some(n) = count else {
        return "--".into();
    };
    let (unit, suffix) = match n {
        0..1000 => return n.to_string(),
        1000..999_500 => (1000., "k"),
        999_500..999_500_000 => (1e6, "M"),
        999_500_000..999_500_000_000 => (1e9, "B"),
        _ => return ">1T".into(),
    };
    let value = n as f64 / unit;
    if value >= 99.95 {
        format!("{value:.0}{suffix}")
    } else {
        let rounded = format!("{value:.1}");
        format!("{}{suffix}", rounded.trim_end_matches(".0"))
    }
}
fn token_reading(app: &App) -> (Option<u64>, Option<u64>) {
    let agent = app.b.agent();
    let ctx = agent.map(|a| a.context).unwrap_or_default();
    let limit = ctx.limit.filter(|n| *n > 0).or_else(|| {
        let m = &agent?.model;
        app.cfg
            .providers
            .get(m.provider)?
            .contexts
            .get(&m.name)
            .copied()
            .filter(|n| *n > 0)
    });
    (ctx.used, limit)
}
fn meter(usage: Option<(u64, u64)>, width: usize, color: Color) -> (Span<'static>, Color) {
    let (used, max) = usage.unwrap_or((0, 1));
    let used = u128::from(used.min(max));
    let max = u128::from(max.max(1));
    let warning = used * 100 >= max * 85;
    // Terminal cells have no alpha. Fade the leading edge with graded stipple.
    let cells = ((used * width as u128 + max / 2) / max).max(u128::from(used > 0)) as usize;
    let mut bar = String::new();
    for pos in 0..width {
        bar.push(match cells.saturating_sub(pos) {
            0 => ' ',
            1 if cells > 1 || used * (width as u128) * 2 < max => '░',
            2 if cells > 2 => '▒',
            _ => '▓',
        });
    }
    (
        fg(bar, if warning { RED } else { color }).bg(SELECT),
        if warning { GOLD } else { INK },
    )
}
fn fg(s: impl Into<String>, c: Color) -> Span<'static> {
    Span::styled(s.into(), Style::default().fg(c))
}
fn rect(a: Rect, x: u16, y: u16, w: u16, h: u16) -> Rect {
    Rect::new(
        a.x + x,
        a.y + y,
        w.min(a.width.saturating_sub(x)),
        h.min(a.height.saturating_sub(y)),
    )
}
fn row(a: Rect, y: u16) -> Rect {
    rect(a, 0, y, a.width, 1)
}
fn fill(f: &mut Frame, a: Rect, bg: Color) {
    f.render_widget(Block::default().bg(bg), a)
}
fn line(f: &mut Frame, a: Rect, l: Vec<Span<'static>>, bg: Color) {
    if !a.is_empty() {
        f.render_widget(Paragraph::new(Line::from(l)).bg(bg), a)
    }
}
fn label(f: &mut Frame, a: Rect, text: impl Into<String>, c: Color, bg: Color) {
    line(f, a, vec![fg(safe(&text.into()), c)], bg)
}
fn window(n: usize, pos: usize, h: u16) -> usize {
    pos.saturating_sub(h as usize / 2)
        .min(n.saturating_sub(h as usize))
}
fn spinner(app: &App) -> char {
    let s = [
        "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏",
        "◐◓◑◒",
        "▁▃▅▇▅▃",
        "·:••:·",
        "◌○●○",
        "|/-\\",
        "•",
        " ",
    ][app.cfg.marker % 8];
    s.chars()
        .nth(app.tick as usize % s.chars().count())
        .unwrap()
}
fn status(a: &Agent, app: &App) -> (String, Color) {
    match a.status {
        State::Running if !a.connection.is_empty() => {
            (format!("{} {}", spinner(app), a.connection), GOLD)
        }
        State::Running => (spinner(app).to_string(), MINT),
        State::Idle => ("Idle".into(), DIM),
        State::Paused => ("Paused".into(), GOLD),
        State::Interrupted => ("Stopped".into(), RED),
        State::Blocked => ("Blocked".into(), GOLD),
        State::Waiting => ("Input".into(), GOLD),
        State::Done if app.monitoring_for(&a.id) => ("Ready".into(), MINT),
        State::Done => (if a.unread { "New" } else { "Done" }.into(), MINT),
    }
}
fn header(f: &mut Frame, a: Rect, app: &App) {
    let mut spans = vec![];
    let (used, limit) = token_reading(app);
    let count = format!("{}/{}", compact(used), compact(limit));
    let width = a.width as usize;
    let reserve = if width >= 108 && app.b.task().is_some_and(|t| t.snapshot.is_some()) {
        34
    } else if width >= 80 {
        14
    } else {
        0
    };
    // Reserve room for four "100%" readings and the context total, even when
    // the terminal is only 52 columns wide. Never wrap a meter to a second row.
    let budget = width.saturating_sub(reserve + 14 + 4 * 4 + count.len());
    let (n, before, after, gap) = if budget >= 33 {
        (((budget - 18) / 5).min(8), "  ", " ", " ")
    } else if budget >= 24 {
        ((budget - 14) / 5, " ", " ", " ")
    } else if budget >= 14 {
        ((budget - 9) / 5, " ", "", " ")
    } else {
        (budget.saturating_sub(4) / 5, " ", "", "")
    };
    for (i, name) in ["CPU", "MEM", "GPU"].iter().enumerate() {
        let val = app.graphs.history[i][7];
        let num = if i == 2 && !app.graphs.gpu {
            "--".into()
        } else {
            format!("{val}%")
        };
        spans.extend([
            fg(
                format!("{}{name}{after}", if i == 0 { "" } else { before }),
                DIM,
            ),
            fg(app.graphs.wave(i, n), [BLUE, MINT, LILAC][i]),
            fg(format!("{gap}{num:>4}"), if val >= 85 { GOLD } else { INK }),
        ]);
    }
    let (bar, ink) = meter(used.zip(limit), n, GOLD);
    spans.extend([
        fg(format!("{before}TOK{after}"), DIM),
        bar,
        fg(format!("{gap}{count}"), ink),
    ]);
    let weekly = app.weekly_percent();
    let (bar, ink) = meter(weekly.map(|v| (u64::from(v), 100)), n, TEAL);
    let num = weekly.map_or_else(|| "--".to_owned(), |v| format!("{v}%"));
    spans.extend([
        fg(format!("{before}WK{after}"), DIM),
        bar,
        fg(format!("{gap}{num:>4}"), ink),
    ]);
    let meter = Line::from(spans);
    let space = a.width.saturating_sub(meter.width() as u16);
    if space > 13 {
        line(
            f,
            rect(a, 0, 0, space, 1),
            vec![
                fg("  cdesk ", BLUE).bold(),
                fg("rust", DIM),
                if space >= 34 && app.b.task().is_some_and(|t| t.snapshot.is_some()) {
                    fg(
                        "   Tasks   ",
                        if app.screen == Screen::Home { INK } else { DIM },
                    )
                    .bg(if app.screen == Screen::Home {
                        SELECT
                    } else {
                        SIDE
                    })
                } else {
                    fg("", DIM)
                },
                if space >= 34 && app.b.task().is_some_and(|t| t.snapshot.is_some()) {
                    fg(
                        "  PrePR  ",
                        if app.screen == Screen::Review {
                            BLUE
                        } else {
                            DIM
                        },
                    )
                    .bg(if app.screen == Screen::Review {
                        SELECT
                    } else {
                        SIDE
                    })
                } else {
                    fg("", DIM)
                },
                fg(
                    if app.background > 0 {
                        format!("   {}", spinner(app))
                    } else {
                        String::new()
                    },
                    MINT,
                ),
            ],
            BAR,
        )
    }
    f.render_widget(
        Paragraph::new(meter).alignment(Alignment::Right).bg(BAR),
        rect(a, if space > 13 { space } else { 0 }, 0, a.width, 1),
    );
}
struct ProjectTab {
    badge: String,
    color: Color,
    width: usize,
    wanted: usize,
}
impl ProjectTab {
    fn new(p: &Project, badge_mode: usize) -> Self {
        let (mut total, mut running, mut waiting) = (0, 0, false);
        for task in p.tasks.iter().filter(|t| !t.finished()) {
            total += task.agents.len();
            for agent in &task.agents {
                running += usize::from(agent.status == State::Running);
                waiting |= agent.status == State::Waiting;
            }
        }
        let color = if p.color != 0 {
            PALETTE[p.color % 8]
        } else if waiting {
            GOLD
        } else if running > 0 {
            MINT
        } else {
            DIM
        };
        let badge = match badge_mode {
            1 => running.to_string(),
            2 => total.to_string(),
            _ => DOTS.get(running).unwrap_or(&"*").to_string(),
        };
        let wanted = p.name.width().max(1);
        Self {
            badge,
            color,
            width: wanted.min(5),
            wanted,
        }
    }
    fn columns(&self) -> usize {
        self.width + self.badge.width() + 7 // Number, padding and gap.
    }
}
fn tabs(f: &mut Frame, a: Rect, app: &App) {
    fill(f, a, BAR);
    let n = app.b.projects.len();
    if n == 0 {
        label(f, a, "  o  New project     n  New task", BLUE, SIDE);
        return;
    }
    // Build a contiguous window around the active project, allowing short
    // names to fit more neighbors on a narrow terminal.
    let active = app.b.tab.min(n - 1);
    let (mut first, mut end) = (active, active);
    let mut visible = VecDeque::new();
    let mut spare = usize::from(a.width - 1);
    while first > 0 || end < n {
        let left = end == n || (first > 0 && active - first < end - active);
        let i = if left { first - 1 } else { end };
        let tab = ProjectTab::new(&app.b.projects[i], app.cfg.badge);
        if tab.columns() > spare {
            break;
        }
        spare -= tab.columns();
        if left {
            first -= 1;
            visible.push_front(tab);
        } else {
            end += 1;
            visible.push_back(tab);
        }
    }
    // Only grow names that would otherwise be clipped. Leave unused space
    // after the last tab once every name fits.
    while spare > 0 {
        let before = spare;
        for tab in visible
            .iter_mut()
            .filter(|t| t.width < t.wanted)
            .take(spare)
        {
            tab.width += 1;
            spare -= 1;
        }
        if spare == before {
            break;
        }
    }
    let mut x = 1;
    for (i, tab) in (first..end).zip(visible) {
        let active = i == app.b.tab;
        let bg = if active { SELECT } else { SIDE };
        let digit = if i < 10 {
            ((i + 1) % 10).to_string()
        } else {
            " ".into()
        };
        let title = clip(&app.b.projects[i].name, tab.width);
        let pad = " ".repeat(tab.width.saturating_sub(title.width()));
        let per = tab.columns() as u16;
        line(
            f,
            rect(a, x, 0, per - 1, 1),
            vec![
                fg(format!(" {digit} "), if active { BLUE } else { DIM }),
                fg(title + &pad + " ", if active { INK } else { DIM }).bold(),
                fg(format!(" {} ", tab.badge), BAR).bg(tab.color),
            ],
            bg,
        );
        x += per;
    }
}
fn side(f: &mut Frame, area: Rect, app: &App) {
    fill(f, area, SIDE);
    let mut heading = vec![fg("  Tasks    ", BLUE).bold()];
    if app.b.show_history
        || app
            .b
            .current()
            .is_some_and(|p| p.tasks.iter().any(Task::finished))
    {
        let label = if app.b.show_history {
            "Hide history"
        } else {
            "History"
        };
        heading.push(fg(
            format!("{} {label}    ", app.cfg.keys["Task history"]),
            if app.b.show_history { MINT } else { DIM },
        ));
    }
    if let Some(name) = app.ws.root.file_name() {
        heading.push(fg(name.to_string_lossy().into_owned(), DIM));
    }
    line(f, row(area, 0), heading, SELECT);
    let Some(p) = app.b.current() else { return };
    let mut lines = vec![];
    let mut selected = 0;
    for (ti, t) in p.tasks.iter().enumerate().filter(|(_, t)| app.b.visible(t)) {
        lines.push((vec![], SIDE));
        let prefix = if t.completed {
            "Done  "
        } else if t.cancelled {
            "Cancelled  "
        } else if t.paused {
            "Paused  "
        } else {
            ""
        };
        lines.push((
            vec![
                fg(
                    format!(
                        "  {prefix}{}",
                        clip(
                            &t.title,
                            (area.width as usize).saturating_sub(prefix.len() + 3)
                        )
                    ),
                    if t.color != 0 {
                        PALETTE[t.color % PALETTE.len()]
                    } else if ti == p.selected {
                        INK
                    } else {
                        DIM
                    },
                )
                .bold(),
            ],
            SIDE,
        ));
        for (ai, a) in t.agents.iter().enumerate() {
            let sel = ti == p.selected && ai == t.selected;
            if sel {
                selected = lines.len()
            }
            let (state, color) = status(a, app);
            let icon = if !a.symbol.is_empty() {
                &a.symbol
            } else if a.color > 0 {
                "•"
            } else {
                " "
            };
            let indent = if a.is_subtask() { "  " } else { "" };
            let avail = (area.width as usize).saturating_sub(state.width() + 8 + indent.len());
            let short = clip(&a.name, avail.clamp(4, 13).min(avail / 2));
            let room = avail.saturating_sub(short.width());
            let m = app.shown_model(t, a);
            let model = m
                .name
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| {
                    app.cfg
                        .providers
                        .get(m.provider)
                        .map_or("CLI", |p| p.name.as_str())
                });
            let level = &m.effort;
            let effort = if room < level.len() + 8 {
                &level[..level.chars().next().map_or(0, char::len_utf8)]
            } else {
                level.as_str()
            };
            let m = clip(
                model.strip_prefix("gpt-").unwrap_or(model),
                room.saturating_sub(effort.len() + 1),
            ) + " "
                + effort;
            let gap = " ".repeat(room.saturating_sub(m.width()) + 1);
            lines.push((
                vec![
                    fg(if sel { " >" } else { "  " }, BLUE),
                    fg(indent, DIM),
                    fg(icon, PALETTE[a.color % 8]),
                    fg(format!(" {short} "), if sel { INK } else { DIM }),
                    fg(m, GREY),
                    fg(gap, DIM),
                    fg(state, color),
                ],
                if sel { SELECT } else { SIDE },
            ));
        }
    }
    let h = area.height.saturating_sub(1);
    let start = window(lines.len(), selected, h);
    for (i, (parts, bg)) in lines.into_iter().skip(start).take(h as usize).enumerate() {
        line(f, row(area, i as u16 + 1), parts, bg)
    }
}
enum ConversationLine<'a> {
    Gap,
    Author,
    Body(TextRow<'a>),
}

fn speaker(f: &mut Frame, area: Rect, role: &str, agent: &str) {
    let (name, text, badge, background) = match role {
        "you" => ("You", BAR, BLUE, USER_MESSAGE),
        "agent" => (agent, MINT, REVIEW_AGENT, BG),
        "system" => ("System", GOLD, BG, BG),
        "monitor" => ("Monitor log", TEAL, SIDE, SIDE),
        _ => (role, DIM, BG, BG),
    };
    let name = clip(name, area.width.saturating_sub(4) as usize);
    line(
        f,
        area,
        vec![fg(format!("  {name}  "), text).bold().bg(badge)],
        background,
    );
}

fn home(f: &mut Frame, a: Rect, app: &App, links: &mut Surface) {
    let w = (a.width / 3).clamp(30, 48);
    side(f, rect(a, 0, 0, w, a.height), app);
    let right = rect(a, w + 2, 0, a.width, a.height);
    links.panel(rect(a, 0, 0, w, a.height));
    links.panel(right);
    let Some(agent) = app.b.agent() else {
        label(f, row(right, 0), "  Tasks", INK, SELECT);
        let start = if app.cfg.setup_complete {
            format!("  Press {} to describe a task.", app.cfg.keys["Task"])
        } else {
            "  Enter  Connect an agent".into()
        };
        label(f, row(right, 3), start, BLUE, BG);
        label(
            f,
            row(right, 5),
            "  Esc   Workspaces, connections and settings",
            DIM,
            BG,
        );
        return;
    };
    let (status, color) = status(agent, app);
    let title = app.b.task().unwrap();
    line(
        f,
        row(right, 0),
        vec![
            fg(format!("  {}   ", agent.name), INK).bold(),
            fg(
                if agent.specialty == Some(Specialty::Monitor)
                    && !agent.name.eq_ignore_ascii_case("Monitor")
                {
                    "Monitor   "
                } else {
                    ""
                },
                TEAL,
            ),
            fg(status, color),
            fg(
                format!("    {}", app.shown_model(title, agent).label()),
                GREY,
            ),
            fg(
                if title.snapshot.is_some() {
                    if title.dirty {
                        "     Review may be outdated"
                    } else {
                        "     Review saved"
                    }
                } else {
                    ""
                },
                DIM,
            ),
        ],
        SELECT,
    );
    let right = with_composer(f, right, app, links);
    let h = right.height.saturating_sub(2) as usize;
    let width = right.width.saturating_sub(4).max(1) as usize;
    let mut lines = Vec::new();
    let mut skipped = 0;
    // Every message occupies at least a spacer, author and body row.
    let visible = (!agent.streaming.is_empty())
        .then_some(("agent", agent.streaming.as_str(), &[][..]))
        .into_iter()
        .chain(
            agent
                .history
                .iter()
                .rev()
                .map(|m| (m.role.as_str(), m.text.as_str(), m.images.as_slice())),
        )
        .take(h.saturating_add(app.scroll).div_ceil(3))
        .map(|(role, text, images)| (role, display_text(text, images, width)))
        .collect::<Vec<_>>();
    for (role, display) in &visible {
        let block = layout_text(&display.text, display.images.iter(), width, None);
        for item in block
            .into_iter()
            .rev()
            .map(ConversationLine::Body)
            .chain([ConversationLine::Author, ConversationLine::Gap])
        {
            if skipped < app.scroll {
                skipped += 1;
            } else {
                lines.push((*role, &display.markup, item));
                if lines.len() >= h {
                    break;
                }
            }
        }
        if lines.len() >= h {
            break;
        }
    }
    if lines.is_empty() && app.scroll > 0 {
        label(
            f,
            row(right, 2),
            "  Beginning of conversation. End returns to latest.",
            DIM,
            BG,
        )
    }
    // A clipped message uses the spare row for its author. This is only a
    // visual label, so scroll offsets and copied body text stay unchanged.
    if let Some(&(role, markup, ConversationLine::Body(_))) = lines.last() {
        lines.push((role, markup, ConversationLine::Author));
    }
    for (i, (role, markup, item)) in lines.into_iter().rev().enumerate() {
        let strip = row(right, i as u16 + 1);
        match item {
            ConversationLine::Gap => {}
            ConversationLine::Author => speaker(f, strip, role, &agent.name),
            ConversationLine::Body(s) => {
                let bg = if role == "you" {
                    fill(f, strip, USER_MESSAGE);
                    fill(f, rect(strip, 0, 0, 1, 1), BLUE);
                    USER_MESSAGE
                } else if role == "monitor" {
                    fill(f, strip, SIDE);
                    fill(f, rect(strip, 0, 0, 1, 1), TEAL);
                    SIDE
                } else {
                    BG
                };
                let area = rect(strip, 2, 0, width as u16, 1);
                links.marked_row(area, Group::History, s.source, s.offset, s.wraps, markup);
                text_row(f, area, s, bg, links);
            }
        }
    }
}
static SYNTAX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?x) //.* | \#.* | "(?:\\.|[^"\\])*" | '(?:\\.|[^'\\])*' | \b(?:fn|function|def|let|const|class|struct|enum|impl|pub|import|use|from|async|await|if|elif|else|match|for|in|while|loop|try|catch|return|true|false|None|True|False|null|new|mut|type|export|self|var|switch|case|break|continue|throw)\b | \b[0-9]+(?:\.[0-9]+)?\b "#).unwrap()
});
fn syntax(s: &str, width: usize) -> Vec<Span<'static>> {
    let text = clip(
        &s.chars()
            .take(width * 2 + 8)
            .collect::<String>()
            .replace('\t', "    "),
        width,
    );
    let mut parts = vec![];
    let mut end = 0;
    for token in SYNTAX.find_iter(&text) {
        if token.start() > end {
            parts.push(fg(&text[end..token.start()], INK))
        }
        let c = match token.as_str().as_bytes()[0] {
            b'/' | b'#' => DIM,
            b'\'' | b'"' => MINT,
            b'0'..=b'9' => GOLD,
            _ => LILAC,
        };
        parts.push(fg(token.as_str(), c));
        end = token.end()
    }
    if end < text.len() {
        parts.push(fg(&text[end..], INK))
    }
    parts
}
fn code(
    f: &mut Frame,
    a: Rect,
    r: &Review,
    side: (bool, u32),
    changed: bool,
    selected: bool,
    surface: &mut Surface,
) {
    let (old, n) = side;
    if n == 0 {
        return;
    }
    let source = if old { &r.doc.old } else { &r.doc.new };
    let bg = if selected {
        SELECT
    } else if changed {
        if old {
            Rgb(56, 30, 42)
        } else {
            Rgb(16, 46, 42)
        }
    } else {
        BG
    };
    let (mark, c) = if changed {
        if old { ("-", RED) } else { ("+", MINT) }
    } else {
        (" ", DIM)
    };
    let note = r.highlights.get(&(if old { "old" } else { "new" }, n));
    let mut parts = vec![fg(
        format!(" {n:4} {mark} "),
        if selected { BLUE } else { c },
    )];
    if note.is_some() {
        parts.push(fg("* ", PINK))
    }
    let gutter = parts.iter().map(Span::width).sum::<usize>() as u16;
    let field = rect(a, gutter, 0, a.width, 1);
    let raw = source.line(n);
    let mut used = 0;
    let visible = raw
        .chars()
        .take_while(|&c| {
            used += if c == '\t' {
                4
            } else {
                unicode_width::UnicodeWidthChar::width(c).unwrap_or(1)
            };
            used <= field.width as usize
        })
        .collect::<String>();
    surface.row(field, Group::Code(r.mode == 0 && old), &visible, 0, false);
    parts.extend(syntax(raw, field.width as usize));
    line(f, a, parts, bg)
}
fn with_composer(f: &mut Frame, area: Rect, app: &App, links: &mut Surface) -> Rect {
    let Some(form) = app.composer() else {
        return area;
    };
    let height = app
        .composer_height(f.area().height)
        .min(area.height.saturating_sub(2));
    let top = area.height - height;
    let field = rect(area, 0, top, area.width, height);
    fill(f, field, SIDE);
    editor(
        f,
        rect(field, 1, 0, field.width.saturating_sub(2), height),
        &form.input,
        SIDE,
        links,
    );
    rect(area, 0, 0, area.width, top)
}

// Discussion rows are display-only. The diff's cursor, line numbers, gaps
// and page expansion always use the original code rows.
struct InlineMessage {
    starts_thread: bool,
    author: Line<'static>,
    text: Paragraph<'static>,
    source: String,
    markup: Markup,
    height: u16,
    background: Color,
}

fn inline_threads(
    app: &App,
    r: &Review,
    anchors: &[(&'static str, u32)],
    width: u16,
    limit: u16,
) -> (u16, Vec<InlineMessage>) {
    let mut messages = Vec::new();
    let mut used = 0;
    let gutter = if width >= 54 { 18 } else { 9 };
    let text_width = width.saturating_sub(gutter).max(1);
    for &(side, num) in anchors {
        let Some(indices) = r.highlights.get(&(side, num)) else {
            continue;
        };
        for &i in indices {
            if used >= limit {
                break;
            }
            let t = &r.threads[i];
            let start = messages.len();
            let status = if app.replying(t) {
                format!("{} {}", spinner(app), app.thread_status(t))
            } else {
                app.thread_status(t).into()
            };
            // Reserve room for the most recent exchange first. Older messages
            // stay accessible in Threads even on a short terminal.
            let pending = (!t.closed && !t.answered()).then_some((true, status.as_str()));
            let history = pending
                .into_iter()
                .chain(t.replies.iter().rev().map(|m| (m.agent, m.body.as_str())))
                .chain([(false, t.body.as_str())]);
            for (n, (agent, body)) in history.enumerate() {
                if used >= limit || t.closed && n >= 2 {
                    break;
                }
                let spare = limit - used;
                let available = if agent && n == 0 && spare > 1 {
                    spare - 1
                } else {
                    spare
                };
                let color = if n == 0 && pending.is_some() {
                    GOLD
                } else {
                    INK
                };
                let source = body
                    .lines()
                    .take(available as usize + 1)
                    .map(safe)
                    .collect::<Vec<_>>()
                    .join("\n");
                let display = display_text(&source, &[], text_width as usize);
                let source = display.text.into_owned();
                let text = Paragraph::new(source.clone())
                    .fg(color)
                    .wrap(Wrap { trim: false });
                let count = text.line_count(text_width).max(1);
                if n >= 2 && count > available as usize {
                    break;
                }
                let height = count.min(available as usize) as u16;
                let author = if agent {
                    fg("PrePR", MINT)
                } else {
                    fg("You", BLUE)
                };
                let mut head = Line::from(author);
                if count > height as usize {
                    head.push_span(fg("…", DIM));
                }
                messages.push(InlineMessage {
                    starts_thread: false,
                    author: head,
                    text,
                    source,
                    markup: display.markup,
                    height,
                    background: if agent { REVIEW_AGENT } else { REVIEW_USER },
                });
                used += height;
            }
            messages[start..].reverse();
            for (n, m) in messages[start..].iter_mut().enumerate() {
                m.starts_thread = n == 0;
                let tag = if gutter == 9 {
                    "  ".into()
                } else if n == 0 {
                    let note = if t.closed { "Done" } else { side };
                    format!("  {:<9}", format!("#{} {note}", t.id))
                } else {
                    "           ".into()
                };
                m.author
                    .spans
                    .insert(0, fg(tag, if t.closed { MINT } else { DIM }));
            }
        }
    }
    // Adjacent threads share a separator. Never pad an unannotated code row.
    let threads = messages.iter().filter(|m| m.starts_thread).count() as u16;
    let padding = threads.saturating_add(u16::from(threads > 0));
    (used.saturating_add(padding).min(limit), messages)
}

fn draw_inline(f: &mut Frame, area: Rect, messages: Vec<InlineMessage>, surface: &mut Surface) {
    let gutter = if area.width >= 54 { 18 } else { 9 };
    let text_rows: u16 = messages.iter().map(|m| m.height).sum();
    // Keep the outside margins first, then separate distinct threads if space allows.
    let padding = area.height.saturating_sub(text_rows);
    let mut y = u16::from(padding > 0);
    let mut separators = padding.saturating_sub(2);
    fill(f, area, BG);
    for (i, m) in messages.into_iter().enumerate() {
        if i > 0 && m.starts_thread && separators > 0 {
            y += 1;
            separators -= 1;
        }
        if y >= area.height {
            break;
        }
        fill(f, rect(area, 0, y, area.width, m.height), m.background);
        f.render_widget(m.author, rect(area, 0, y, gutter, 1));
        let field = rect(area, gutter, y, area.width, m.height);
        f.render_widget(m.text, field);
        surface.discussion(f.buffer_mut(), field, &m.source, &m.markup);
        y += m.height;
    }
}
fn review(f: &mut Frame, a: Rect, app: &App, links: &mut Surface) {
    let Some(r) = &app.rev else { return };
    let outdated = r.threads.iter().filter(|t| t.outdated).count();
    let thread_hint = if outdated == 0 {
        String::new()
    } else {
        format!(
            "    {outdated} outdated    {} Threads",
            app.cfg.review_keys["Threads"]
        )
    };
    let refresh = match app.cfg.review_keys["Refresh"].as_str() {
        "R" => "Shift+R",
        key => key,
    };
    let w = (a.width / 4).clamp(18, 42);
    let pane = rect(a, 0, 0, w, a.height);
    let body = with_composer(f, rect(a, w + 2, 0, a.width, a.height), app, links);
    links.panel(pane);
    links.panel(body);
    fill(f, pane, SIDE);
    label(
        f,
        row(pane, 0),
        format!(
            "  Files  {}   {}",
            r.visible.len(),
            if r.hide_tests { "Tests hidden" } else { "All" }
        ),
        if r.files_focus { BLUE } else { INK },
        SELECT,
    );
    let Some(file) = r.file() else {
        let hint = if r.files.is_empty() {
            format!("  No changes yet. {refresh} to refresh.")
        } else {
            format!(
                "  No files visible. Press {} to show tests.",
                app.cfg.review_keys["Toggle tests"]
            )
        };
        label(f, row(body, 2), hint, GOLD, BG);
        if outdated > 0 {
            label(f, row(body, 4), thread_hint, GOLD, BG);
        }
        return;
    };
    let h = pane.height.saturating_sub(1);
    let start = window(r.visible.len(), r.pos, h.saturating_sub(3));
    let mut y = 1;
    let mut repo = "";
    for (index, &i) in r.visible.iter().enumerate().skip(start) {
        let file = &r.files[i];
        if y >= pane.height {
            break;
        }
        if file.repo != repo {
            repo = &file.repo;
            label(f, row(pane, y), format!("  {repo}"), BLUE, SIDE);
            y += 1;
        }
        let sel = index == r.pos;
        let s = if file.viewed {
            "v"
        } else {
            file.status.as_str()
        };
        let color = match s {
            "A" | "v" => MINT,
            "D" => RED,
            _ => GOLD,
        };
        let name = tail(&file.path, w as usize - 8);
        line(
            f,
            row(pane, y),
            vec![
                fg(if sel { " > " } else { "   " }, BLUE),
                fg(format!("{s} "), color),
                fg(name, if file.viewed { DIM } else { INK }),
                fg(if file.comments > 0 { " *" } else { "" }, PINK),
            ],
            if sel { SELECT } else { SIDE },
        );
        y += 1;
    }
    let d = &r.doc;
    let info = if file.prev != file.path {
        format!("{} → {}", file.prev, file.path)
    } else {
        file.path.clone()
    };
    line(
        f,
        row(body, 0),
        vec![
            fg(
                format!("  {}   ", MODES[r.mode as usize]),
                if r.files_focus { INK } else { BLUE },
            ),
            fg(tail(&info, (body.width as usize).saturating_sub(37)), INK),
            fg(format!("   +{}", d.added), MINT),
            fg(format!(" -{}", d.removed), RED),
        ],
        SELECT,
    );
    let bottom = body.height.saturating_sub(1);
    let (notes, thread) = inline_threads(app, r, &[("file", 0)], body.width, (bottom / 3).min(5));
    if notes > 0 {
        draw_inline(f, rect(body, 0, 1, body.width, notes), thread, links);
    }
    if d.rows.is_empty() {
        label(
            f,
            row(body, 2 + notes),
            format!(
                "  {}",
                if d.note.is_empty() {
                    "No text changes"
                } else {
                    &d.note
                }
            ),
            GOLD,
            BG,
        );
    }
    let height = bottom.saturating_sub(1 + notes);
    let first = window(d.rows.len(), d.pos, height);
    let mut rows = VecDeque::new();
    let mut used = 0;
    for (j, item) in d.rows.iter().enumerate().skip(first).take(height as usize) {
        let discussion = match item {
            Row::Code(_, s) if !r.highlights.is_empty() => {
                let mut anchors = [("new", s.new), ("old", s.old)];
                if d.left {
                    anchors.reverse();
                }
                let limit = if j == d.pos {
                    height.saturating_sub(1)
                } else {
                    (height / 2).min(10)
                };
                inline_threads(app, r, &anchors, body.width, limit)
            }
            _ => (0, Vec::new()),
        };
        used += 1 + discussion.0;
        rows.push_back((j, discussion));
        if j == d.pos {
            while used > height && rows.len() > 1 {
                let (_, (lines, _)) = rows.pop_front().unwrap();
                used -= 1 + lines;
            }
        }
        if j >= d.pos && used >= height {
            break;
        }
    }
    let mut y = 1 + notes;
    for (j, (lines, discussion)) in rows {
        let item = &d.rows[j];
        let area = row(body, y);
        let active = j == d.pos && !r.files_focus;
        match *item {
            Row::Gap(l, u) => label(
                f,
                area,
                format!("        {} unchanged lines", u - l),
                DIM,
                if active { SELECT } else { BAR },
            ),
            Row::Code(_, s) => {
                let old = d.left && s.old > 0 || s.new == 0;
                if r.mode == 0 {
                    let mid = area.width.saturating_sub(2) / 2;
                    code(
                        f,
                        rect(area, 0, 0, mid, 1),
                        r,
                        (true, s.old),
                        s.changed,
                        active && old,
                        links,
                    );
                    code(
                        f,
                        rect(area, mid + 2, 0, mid, 1),
                        r,
                        (false, s.new),
                        s.changed,
                        active && !old,
                        links,
                    );
                    fill(f, rect(area, mid, 0, 2, 1), BAR);
                } else {
                    code(
                        f,
                        area,
                        r,
                        (old, if old { s.old } else { s.new }),
                        s.changed && r.mode != 2,
                        active,
                        links,
                    );
                }
            }
        }
        y += 1;
        if lines > 0 {
            draw_inline(
                f,
                rect(body, 0, y, body.width, lines.min(bottom.saturating_sub(y))),
                discussion,
                links,
            );
            y += lines;
        }
    }
    if let Some(input) = app.composer() {
        label(
            f,
            row(body, bottom),
            format!("  {}    PrePR", input.title),
            BLUE,
            SELECT,
        );
    } else {
        let hint = if app.b.task().is_some_and(|task| task.dirty) {
            format!("    {refresh}  Refresh")
        } else {
            String::new()
        };
        let reviewer = app
            .b
            .task()
            .and_then(|t| t.agents.iter().find(|a| a.reviewer))
            .filter(|a| !matches!(a.status, State::Done | State::Idle))
            .map(|a| format!("     PrePR agent  {}", status(a, app).0))
            .unwrap_or_default();
        label(
            f,
            row(body, bottom),
            format!(
                "  Snapshot #{}    {} / {}{thread_hint}{hint}{reviewer}",
                r.sid,
                r.pos + 1,
                r.visible.len()
            ),
            DIM,
            SIDE,
        )
    }
}

fn list(f: &mut Frame, a: Rect, items: &[String], sel: usize) {
    let start = window(items.len(), sel, a.height);
    for (i, item) in items.iter().enumerate().skip(start).take(a.height as usize) {
        let active = i == sel;
        line(
            f,
            row(a, (i - start) as u16),
            vec![
                fg(if active { " > " } else { "   " }, BLUE),
                fg(
                    clip(item, (a.width as usize).saturating_sub(4)),
                    if active { INK } else { DIM },
                ),
            ],
            if active { SELECT } else { SIDE },
        );
    }
}
fn nav_width(area: Rect) -> u16 {
    (area.width / 3).clamp(20, 36)
}
fn split_pane(f: &mut Frame, a: Rect, name: &str, left: &[String], sel: usize) -> Rect {
    label(f, row(a, 0), format!("  {name}"), BLUE, SELECT);
    let w = nav_width(a);
    let nav = rect(a, 0, 2, w, a.height);
    fill(f, nav, SIDE);
    list(f, nav, left, sel);
    rect(a, w + 3, 2, a.width.saturating_sub(1), a.height)
}
fn pane(f: &mut Frame, a: Rect, name: &str, left: &[String], sel: usize, lines: &[String]) {
    let right = split_pane(f, a, name, left, sel);
    let text = lines
        .iter()
        .map(|s| safe(s))
        .collect::<Vec<_>>()
        .join("\n\n");
    f.render_widget(
        Paragraph::new(text).fg(INK).wrap(Wrap { trim: false }),
        right,
    )
}
fn names(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}
fn title(app: &App) -> Vec<String> {
    match app.screen{
        Screen::Menu=>names(&[["Choose colors, fonts, shortcuts and agent preferences.","Manage CLI logins, API keys and automatic routing.","Choose models, reasoning effort and Agent Override.","Save or apply a workspace template.","Browse board and review shortcuts.","Save this workspace and exit cdesk."][app.menu]]),
        Screen::Settings if app.menu==6 => vec![
            if app.cfg.max_helpers == 0 {
                "Automatic subtasks    Off".into()
            } else {
                format!("Max automatic subtasks    {}", app.cfg.max_helpers)
            },
            format!("Left / Right    0 to {MAX_HELPERS}    0 turns delegation off"),
            "Monitors use a slot. You can still message the lead.".into(),
            "Subtasks use their role in Models. Overrides turn delegation off.".into(),
            "Applies on the next run. Manual agents and PrePR are separate.".into(),
        ],
        Screen::Settings if app.menu==3 => vec![
            "Whisper Small   ·   Local".into(),
            "French / English   ·   Auto-detect".into(),
            "System microphone".into(),
            if app.voice.installed() {
                format!("Enter   Test dictation\n{}   Start / stop in a text field", app.cfg.keys["Dictate"])
            } else {
                format!("Enter   Test dictation\n{}   Download model (465 MiB)", app.cfg.keys["Dictate"])
            }
        ],
        Screen::Settings=>vec![match app.menu{
            0=>"Press Enter to edit the keyboard shortcuts.".into(),
            1=>format!("{}    {}    Enter cycles markers",spinner(app),RUNNERS[app.cfg.marker%8]),
            2=>format!("{}    Enter cycles display",["Running agents · dots","Running agents · number","All agents · number"][app.cfg.badge%3]),
            _=>String::new()
        }],
        Screen::Spaces=>vec![format!("Workspace     {}",app.ws.root.display()),"Templates include project names, colors, agent names and task model overrides. Prompts, keys and conversations stay private.".into()],
        Screen::Actions => {
            let action = match app.actions().nth(app.menu) {
                Some(BoardAction::NewProject) => return vec!["Create a project tab. Use F2 to pick its color.".into()],
                Some(BoardAction::EditProject) => return vec![
                    app.b.current().unwrap().name.clone(),
                    "Rename this project or change its tab color with F2.".into(),
                ],
                Some(BoardAction::RemoveProject) => return vec![
                    app.b.current().unwrap().name.clone(),
                    "Remove this project and its tasks from the board. Worktrees stay on disk.".into(),
                    format!("{}   Undo removal", app.cfg.keys["Restore"]),
                ],
                Some(BoardAction::RestoreProject) => {
                    let Some(Removed::Project(p)) = app.b.removed.last() else { return vec![] };
                    return vec![p.name.clone(), "Restore this project and its tasks to the board.".into()];
                }
                Some(BoardAction::Task(action)) => action,
                None => return vec![],
            };
            let Some(t) = app.b.task() else { return vec![] };
            let mut info = vec![t.title.clone(), action.hint().into()];
            match action {
                TaskAction::Color => info.insert(1, format!("Color   {}", COLORS[t.color % COLORS.len()])),
                TaskAction::ModelOverride => {
                    let current = match t.effective_override(&app.cfg) {
                        Some(m) => {
                            let source = if t.model_override.is_some() { "This task" } else { "From Agent Override" };
                            let provider = app.cfg.providers.get(m.provider).map_or("Missing connection", |p| p.name.as_str());
                            format!("{source}    {provider}    {}", m.label())
                        }
                        None => "Use Settings    Auto routing".into(),
                    };
                    info.insert(1, current);
                    info.push("Enter   Choose model     Left / Right   Effort".into());
                    if t.model_override.is_some() {
                        info.push("Choose Use Settings to clear this task’s override.".into());
                    }
                    if t.agents.iter().any(|a| app.live.contains_key(&a.id)) {
                        info.push("Running agents switch on their next run.".into());
                    }
                }
                TaskAction::Complete | TaskAction::Cancel => info.push(format!("{}   Task history", app.cfg.keys["Task history"])),
                _ => {}
            }
            info
        },
        _=>vec![]
    }
}
fn appearance(f: &mut Frame, a: Rect, app: &App) {
    let prefs = app.cfg.appearance;
    let scheme = app.menu == COLOR_ROW;
    let (choices, active) = if scheme {
        (Scheme::ALL.map(Scheme::name), prefs.scheme.name())
    } else {
        (Font::ALL.map(Font::name), prefs.font.name())
    };
    let right = split_pane(f, a, "Settings", &names(app.settings_items()), app.menu);
    let header = format!("{}   /   {}", prefs.scheme.name(), prefs.font.name());
    line(
        f,
        row(right, 0),
        vec![fg(clip(&header, right.width as usize), INK).bold()],
        BG,
    );
    let y = match right.height {
        0..=6 => 0,
        7..=8 => 1,
        _ => 2,
    };
    for (i, name) in choices.iter().enumerate() {
        let on = active == *name;
        let strip = row(right, y + i as u16);
        let strip = rect(strip, 0, 0, 26, 1);
        line(
            f,
            strip,
            vec![
                fg(if on { " > " } else { "   " }, BLUE),
                fg(format!("{}  ", i + 1), DIM),
                fg(*name, if on { INK } else { DIM }),
            ],
            if on { SELECT } else { BG },
        );
    }
    let available = right.height.saturating_sub(u16::from(right.height >= 9));
    let preview_area = rect(right, 0, 0, right.width, available);
    let specimen = if right.width >= 58 {
        rect(preview_area, 29, y, right.width - 29, available)
    } else {
        rect(preview_area, 0, y + 7, right.width, available)
    };
    if specimen.height >= 4 {
        let specimen = rect(specimen, 0, 0, 50, specimen.height);
        line(
            f,
            row(specimen, 0),
            vec![fg("  Project overview  ", BLUE).bold(), fg("⠇", MINT)],
            SELECT,
        );
        line(
            f,
            row(specimen, 1),
            vec![
                fg("  main   ", INK),
                fg("⠸  ", MINT),
                fg("Model   High", GREY),
            ],
            SIDE,
        );
        line(
            f,
            row(specimen, 2),
            vec![fg("    Build    ", INK), fg("Input", GOLD)],
            SIDE,
        );
        line(
            f,
            row(specimen, 3),
            vec![fg("    Test     ", INK), fg("Done", MINT)],
            SIDE,
        );
        if specimen.height >= 8 {
            line(
                f,
                row(specimen, 5),
                vec![fg(" -  sort(items)", RED)],
                Rgb(56, 30, 42),
            );
            line(
                f,
                row(specimen, 6),
                vec![fg(" +  sort_by_key(items)", MINT)],
                Rgb(16, 46, 42),
            );
        }
        if specimen.height >= 11 {
            label(f, row(specimen, 8), "  0O  1Il  {}  []  =>  /_", DIM, BG);
            line(
                f,
                row(specimen, 10),
                vec![
                    fg(" > ", BLUE).bold(),
                    fg("Run checks ", INK),
                    fg(" ", BAR).bg(MINT),
                ],
                SIDE,
            );
        }
    }
    let note = if !app.font_notice.is_empty() && !scheme {
        &app.font_notice
    } else {
        "Changes save automatically"
    };
    if right.height >= 9 {
        label(
            f,
            row(right, right.height - 1),
            clip(note, right.width as usize),
            DIM,
            BG,
        );
    }
}
fn settings(f: &mut Frame, a: Rect, app: &App) {
    let (heading, items) = match app.screen {
        Screen::Menu => ("Menu", names(&MENU)),
        Screen::Settings if matches!(app.menu, COLOR_ROW | FONT_ROW) => {
            return appearance(f, a, app);
        }
        Screen::Settings => ("Settings", names(app.settings_items())),
        Screen::Spaces => ("Workspaces", names(&SPACES.map(|(label, _)| label))),
        Screen::Connections => return connections::draw(f, a, app),
        Screen::Actions => {
            let mut items: Vec<_> = app
                .actions()
                .map(|action| action.label().to_owned())
                .collect();
            let mut sel = app.menu;
            let split = items.len() - app.task_actions().len();
            if split < items.len() && items.len() + 3 <= usize::from(a.height) {
                items.insert(split, String::new());
                sel += usize::from(sel >= split);
            }
            return pane(f, a, "Actions", &items, sel, &title(app));
        }
        _ => return,
    };
    pane(f, a, heading, &items, app.menu, &title(app))
}
fn picker_rows(f: &mut Frame, rows: Rect, app: &App) {
    let choices = app.model_choices();
    if !choices.iter().any(|c| c.provider.is_some()) {
        let hint = if app.picking_harness_model() && !app.cfg.providers.iter().any(|p| p.auto) {
            "  Enable a provider for the harness in Subscriptions."
        } else if app.refreshing.is_empty() {
            "  No models checked. Edit in Subscriptions."
        } else {
            "  Loading models…"
        };
        label(f, row(rows, choices.len() as u16), hint, DIM, BG);
    }
    if choices.is_empty() || rows.height < 2 {
        return;
    }
    // The cursor counts choices only. Budget one extra row for each provider,
    // including the heading at the top when scrolling through a long group.
    let selected = app.menu.min(choices.len() - 1);
    let mut first = selected;
    let mut end = selected + 1;
    let mut free = rows.height as usize - 1 - usize::from(choices[selected].provider.is_some());
    while free > 0 {
        let above = first.checked_sub(1).map(|i| {
            1 + usize::from(
                choices[i].provider.is_some() && choices[i].provider != choices[first].provider,
            )
        });
        let below = choices
            .get(end)
            .map(|c| 1 + usize::from(c.provider != choices[end - 1].provider));
        let up = above.filter(|&cost| cost <= free);
        let down = below.filter(|&cost| cost <= free);
        if let Some(cost) = up
            && (down.is_none() || selected - first < end - selected)
        {
            first -= 1;
            free -= cost;
        } else if let Some(cost) = down {
            end += 1;
            free -= cost;
        } else {
            break;
        }
    }
    let mut y = 0;
    let mut last = None;
    for (i, choice) in choices.iter().enumerate().take(end).skip(first) {
        if let Some(index) = choice.provider
            && last != Some(index)
        {
            let p = &app.cfg.providers[index];
            let kind = if p.url.is_empty() { "CLI" } else { "API" };
            line(
                f,
                row(rows, y),
                vec![
                    fg("  ", SIDE),
                    fg(clip(&p.name, rows.width.saturating_sub(10) as usize), BLUE).bold(),
                    fg(format!("   {kind}"), DIM),
                ],
                SIDE,
            );
            last = Some(index);
            y += 1;
        }
        let active = i == selected;
        line(
            f,
            row(rows, y),
            vec![
                fg(if active { "  > " } else { "    " }, BLUE),
                fg(
                    clip(choice.name, rows.width.saturating_sub(5) as usize),
                    if active { INK } else { GREY },
                ),
            ],
            if active { SELECT } else { BG },
        );
        y += 1;
    }
}

fn models(f: &mut Frame, a: Rect, app: &App) {
    let w = (a.width as usize).saturating_sub(38).clamp(10, 32);
    if app.screen == Screen::Picker {
        let title = match app.model_target {
            ModelTarget::Task => "Model override · This task",
            ModelTarget::NewTask => "New task · Model override",
            ModelTarget::AllTasks => "Agent Override · All tasks",
            ModelTarget::Route(i) => ROLES[i],
        };
        label(f, row(a, 0), format!("  {title}"), BLUE, SELECT);
        picker_rows(f, rect(a, 0, 2, a.width, a.height), app);
        return;
    }
    label(
        f,
        row(a, 0),
        "  Models    Changes save automatically",
        BLUE,
        SELECT,
    );
    label(
        f,
        row(a, 2),
        format!("    {:18}  {:w$}  Effort", "Applies to", "Model"),
        DIM,
        BG,
    );
    let count = ROLES.len() + 1;
    let first = window(count, app.menu, a.height.saturating_sub(3));
    for i in first..count {
        let active = i == app.menu;
        let mut name = if i == 0 {
            "Agent Override".to_string()
        } else {
            ROLES[i - 1].to_string()
        };
        let global = app
            .cfg
            .agent_override
            .as_ref()
            .filter(|m| m.provider < app.cfg.providers.len());
        let m = if active {
            &app.target
        } else if i == 0 {
            global.unwrap_or(&app.cfg.routes[0])
        } else {
            &app.cfg.routes[i - 1]
        };
        let no_model = i == 0 && global.is_none();
        let provider = &app.cfg.providers[m.provider];
        let m = provider.resolve(m);
        if i != 0 && i != 4 && !provider.harness_allows(&m.name) {
            name += " (off)"
        }
        let model = if no_model {
            if app.cfg.agent_override.is_some() {
                "Missing connection".into()
            } else {
                "Disabled".into()
            }
        } else if m.name.is_empty() {
            format!("Set by {}", provider.name)
        } else {
            m.name.clone()
        };
        let effort = if no_model { "" } else { m.effort_name() };
        line(
            f,
            row(a, (3 + i - first) as u16),
            vec![
                fg(if active { "  > " } else { "    " }, BLUE),
                fg(format!("{name:18}  "), INK),
                fg(format!("{:w$}  ", clip(&model, w)), GREY),
                fg(effort, if active { GOLD } else { MINT }),
                fg(
                    if i == 0 && !no_model {
                        "    All tasks"
                    } else {
                        ""
                    },
                    BLUE,
                ),
            ],
            if active { SELECT } else { BG },
        );
    }
    if app.menu == 0 || app.cfg.agent_override.is_some() {
        label(
            f,
            row(a, 11),
            "    Agent Override applies to all tasks and PrePR. Task overrides take priority.",
            BLUE,
            BG,
        );
        label(
            f,
            row(a, 12),
            "    An override disables specialist delegation and automatic fallback.",
            DIM,
            BG,
        );
    }
    if app.menu == 0 && app.cfg.agent_override.is_none() {
        return;
    }
    let p = &app.cfg.providers[app.target.provider];
    label(
        f,
        row(a, 14),
        format!(
            "    {}     {}",
            p.name,
            if p.url.is_empty() {
                "CLI subscription"
            } else {
                "API"
            }
        ),
        BLUE,
        BG,
    );
}
fn setup_view(f: &mut Frame, area: Rect, app: &App) -> String {
    let Some(setup) = app.setup.as_ref() else {
        return String::new();
    };
    let choice = &setup.choices[app.menu];
    let p = &choice.provider;
    let w = area.width.min(84);
    let h = area.height.min(20);
    let card = rect(area, (area.width - w) / 2, (area.height - h) / 2, w, h);
    fill(f, card, SIDE);
    line(
        f,
        row(card, 0),
        vec![
            fg("  cdesk    ", INK).bold(),
            fg("Agent setup", BLUE).bold(),
        ],
        SELECT,
    );
    let inner = rect(card, 2, 0, w - 4, h);
    let title = if app.cfg.setup_complete {
        "Check an agent CLI"
    } else {
        "Choose an agent CLI for all workspaces"
    };
    line(f, row(inner, 2), vec![fg(title, INK).bold()], SIDE);
    let count = (h - 11).clamp(2, 4);
    let start = window(setup.choices.len(), app.menu, count);
    for (i, c) in setup
        .choices
        .iter()
        .enumerate()
        .skip(start)
        .take(count as usize)
    {
        let selected = app.menu == i;
        let name = clip(&c.provider.name, 22);
        line(
            f,
            row(inner, 4 + (i - start) as u16),
            vec![
                fg(if selected { " > " } else { "   " }, BLUE),
                fg(format!("{name:24}"), if selected { INK } else { DIM }),
                if c.path.is_some() {
                    fg("Found", MINT)
                } else {
                    fg("Not found", GOLD)
                },
            ],
            if selected { SELECT } else { SIDE },
        );
    }
    let y = 5 + count.min(setup.choices.len() as u16);
    let width = inner.width as usize;
    let path = choice
        .path
        .as_deref()
        .map_or_else(|| p.cli.clone(), |path| path.display().to_string());
    label(f, row(inner, y), tail(&path, width), DIM, SIDE);
    let (status, detail, color, action) = match &setup.stage {
        Stage::Choose if choice.path.is_none() => (
            "Ctrl+click to install, then check again.".into(),
            choice.install_url().to_owned(),
            GOLD,
            "Check again",
        ),
        Stage::Choose => (
            "Check your CLI sign-in.".into(),
            "Checks login and models without sending a task.".into(),
            BLUE,
            "Check",
        ),
        Stage::Checking(_) => (
            format!("{}  Checking sign-in and models", spinner(app)),
            String::new(),
            MINT,
            "",
        ),
        Stage::SignIn => ("Press Enter to sign in".into(), String::new(), GOLD, ""),
        Stage::Error(reason) => (
            "Connection check failed".into(),
            reason.clone(),
            RED,
            "Retry",
        ),
        Stage::Ready => {
            let m = p.resolve(&Model::default());
            let effort = if m.effort.is_empty() {
                String::new()
            } else {
                format!("   {}", m.effort_name())
            };
            let status = format!(
                "Signed in    {} {}",
                p.models.len(),
                if p.models.len() == 1 {
                    "model"
                } else {
                    "models"
                }
            );
            let note = if app.cfg.setup_complete {
                "Keep current model choices."
            } else {
                "Use for all roles, including PrePR."
            };
            (
                status,
                format!(
                    "{}{effort}\n{note}",
                    clip(&m.name, width.saturating_sub(effort.len()))
                ),
                MINT,
                if app.cfg.setup_complete {
                    "Save"
                } else {
                    "Use CLI"
                },
            )
        }
    };
    let y = y + if h >= 16 { 2 } else { 1 };
    line(
        f,
        row(inner, y),
        vec![fg(safe(&status), color).bold()],
        SIDE,
    );
    let detail = detail.lines().map(safe).collect::<Vec<_>>().join("\n");
    f.render_widget(
        Paragraph::new(detail).fg(INK).wrap(Wrap { trim: true }),
        rect(inner, 0, y + 1, inner.width, h),
    );
    if h >= 18 && !matches!(setup.stage, Stage::Error(_)) {
        let path = app.ws.settings_path().display().to_string();
        line(
            f,
            row(inner, h - 2),
            vec![fg("Settings   ", BLUE), fg(tail(&path, width - 11), DIM)],
            SIDE,
        );
    }
    let back = if setup.from_connection.is_some() {
        "Back"
    } else {
        "Later"
    };
    match setup.stage {
        Stage::Checking(_) => format!("  Esc  {back}"),
        Stage::SignIn => format!("  e  Edit path    Esc  {back}"),
        _ => format!("  Enter  {action}    e  Edit path    Esc  {back}"),
    }
}
fn more(f: &mut Frame, a: Rect, app: &App, links: &mut Surface) {
    match app.screen {
        Screen::Threads => {
            let r = app.rev.as_ref().unwrap();
            let labels = r
                .threads
                .iter()
                .map(|t| {
                    let status = app.thread_status(t);
                    format!("{status} #{}  {}", t.id, t.path)
                })
                .collect::<Vec<_>>();
            let right = split_pane(f, a, "Threads", &labels, app.menu);
            let right = with_composer(f, right, app, links);
            links.panel(right);
            links.panel(rect(a, 0, 2, right.x.saturating_sub(a.x + 3), right.height));
            let Some(t) = r.threads.get(app.menu) else {
                label(f, row(right, 0), "No comments yet.", DIM, BG);
                return;
            };
            label(
                f,
                row(right, 0),
                format!("{}    Snapshot #{}", t.location(), t.sid),
                BLUE,
                BG,
            );
            let mut lines = vec![];
            if t.outdated {
                lines.push(Line::styled(
                    "Outdated. Replies discuss the original code.",
                    GOLD,
                ));
                if let Some(code) = r.original_line(t) {
                    lines.push(Line::styled(
                        format!("Original line {}    {}", t.line, safe(code)),
                        DIM,
                    ));
                }
            }
            let mut message = |agent: bool, body: &str| {
                lines.push(Line::default());
                lines.push(if agent {
                    Line::styled("PrePR", MINT)
                } else {
                    Line::styled("You", PINK)
                });
                lines.extend(emphasis_lines(body, right.width as usize));
            };
            message(false, &t.body);
            for m in &t.replies {
                message(m.agent, &m.body);
            }
            let area = rect(right, 0, 1, right.width, right.height);
            let content = Paragraph::new(lines).fg(INK).wrap(Wrap { trim: false });
            let max = content
                .line_count(area.width)
                .saturating_sub(area.height as usize);
            let start = max.saturating_sub(app.scroll).min(u16::MAX as usize);
            f.render_widget(content.scroll((start as u16, 0)), area);
        }
        Screen::Git | Screen::Plan => {
            label(
                f,
                row(a, 0),
                if app.screen == Screen::Plan {
                    "  PLAN.md     e   Edit"
                } else {
                    "  Git    Task worktrees"
                },
                BLUE,
                SELECT,
            );
            let plan = (app.screen == Screen::Plan).then(|| emphasis(&app.doc, a.width as usize));
            let doc = plan.as_ref().map_or(app.doc.as_str(), |p| p.text.as_ref());
            for (i, (offset, s)) in doc
                .split_inclusive('\n')
                .scan(0, |pos, line| {
                    let at = *pos;
                    *pos += line.len();
                    Some((at, line.trim_end_matches(['\r', '\n'])))
                })
                .skip(app.scroll)
                .take(a.height.saturating_sub(2) as usize)
                .enumerate()
            {
                let area = row(a, (i + 2) as u16);
                line(f, area, syntax(s, a.width as usize), BG);
                if let Some(plan) = &plan {
                    links.marked_row(area, Group::Code(false), s, offset, false, &plan.markup);
                }
            }
        }
        Screen::Keys => {
            let (bindings, config) = app.bindings();
            let title = if app.key_capture {
                "  Press the new key    Esc cancels".to_string()
            } else {
                format!(
                    "  {} keys    Tab  Switch section    Enter  Select",
                    if app.key_review {
                        "PrePR"
                    } else {
                        "Task board"
                    }
                )
            };
            label(f, row(a, 0), title, BLUE, SELECT);
            let mut entries = bindings
                .iter()
                .map(|(name, _)| format!("{:15}  {}", config[*name], name))
                .collect::<Vec<_>>();
            entries.push("Restore shortcuts for this section…".into());
            list(f, rect(a, 0, 2, a.width, a.height), &entries, app.menu)
        }
        Screen::Help => {
            label(f, row(a, 0), "  Keyboard shortcuts", BLUE, SELECT);
            let items = app.help_items();
            for (i, (k, v)) in items
                .iter()
                .skip(
                    app.scroll
                        .min(items.len().saturating_sub(a.height as usize - 2)),
                )
                .take(a.height as usize - 2)
                .enumerate()
            {
                line(
                    f,
                    row(a, i as u16 + 2),
                    vec![fg(format!("    {k:18}"), BLUE), fg(*v, INK)],
                    BG,
                )
            }
        }
        _ => settings(f, a, app),
    }
}
fn modal(f: &mut Frame, a: Rect, title: &str, w: u16, h: u16) -> Rect {
    // Leave the board visible for orientation without competing with the prompt.
    f.buffer_mut()
        .set_style(a, Style::reset().bg(BG).fg(Rgb(86, 105, 122)));
    let width = w.min(a.width - 2);
    let height = h.min(a.height);
    let r = rect(
        a,
        (a.width - width) / 2,
        (a.height - height) / 2,
        width,
        height,
    );
    f.render_widget(Clear, r);
    fill(f, r, SIDE);
    label(f, row(r, 0), format!("  {title}"), BLUE, SELECT);
    rect(r, 2, 1, width - 4, height - 1)
}
// Ratatui paints the text and the caret. Only actual, visible attachments
// get OSC 8 links, emitted by the terminal backend after the frame diff.
#[derive(Clone, PartialEq)]
pub struct VisibleLink {
    pub x: u16,
    pub y: u16,
    pub label: String,
    pub file: std::path::PathBuf,
    pub field: bool,
}
#[derive(Default)]
struct TextRow<'a> {
    text: String,
    source: &'a str,
    offset: usize,
    wraps: bool,
    marks: Vec<(usize, &'a ImageLink)>,
    caret: Option<usize>,
}
fn layout_text<'a>(
    text: &'a str,
    images: impl Iterator<Item = &'a ImageLink>,
    width: usize,
    cursor: Option<usize>,
) -> Vec<TextRow<'a>> {
    let mut images = images.peekable();
    let mut rows = Vec::new();
    let mut row = TextRow::default();
    let mut used = 0;
    let mut at = 0;
    let mut finish = |row: &mut TextRow<'a>, end: usize, wraps: bool| {
        row.source = &text[row.offset..end.min(text.len())];
        row.wraps = wraps;
        rows.push(std::mem::take(row));
        row.offset = (end + usize::from(!wraps)).min(text.len());
    };
    while at < text.len() || cursor == Some(at) {
        let image = images.next_if(|img| img.start == at).filter(|img| {
            img.label.width() <= width
                && (if img.filename.is_some() {
                    img.label.starts_with("[File #") && !img.label.chars().any(char::is_control)
                } else {
                    img.label
                        .strip_prefix("[Image #")
                        .and_then(|s| s.strip_suffix(']'))
                        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                })
                && img.label.ends_with(']')
                && text[at..].starts_with(&img.label)
        });
        if let Some(image) = image {
            let len = image.label.width();
            if used + len > width {
                finish(&mut row, at, true);
                used = 0;
            }
            if cursor == Some(at) {
                row.caret = Some(used);
            }
            row.marks.push((used, image));
            row.text.push_str(&image.label);
            used += len;
            at += image.label.len();
            continue;
        }
        let c = text[at..].chars().next().unwrap_or(' ');
        let active = cursor == Some(at);
        if c != '\n' || active {
            let mut cells = if c == '\t' {
                4 - used % 4
            } else {
                unicode_width::UnicodeWidthChar::width(c).unwrap_or(1)
            };
            if used + cells > width {
                finish(&mut row, at, true);
                used = 0;
                if c == '\t' {
                    cells = 4;
                }
            }
            if active {
                row.caret = Some(used);
            }
            if c.is_control() {
                row.text.extend(std::iter::repeat_n(' ', cells));
            } else {
                row.text.push(c);
            }
            used += cells;
        }
        if c == '\n' {
            finish(&mut row, at, false);
            used = 0;
        }
        at += c.len_utf8();
    }
    finish(&mut row, text.len(), false);
    rows
}

fn text_row(f: &mut Frame, area: Rect, row: TextRow, bg: Color, links: &mut Surface) {
    label(f, area, row.text, INK, bg);
    for (x, link) in row.marks {
        let target = rect(area, x as u16, 0, link.label.width() as u16, 1);
        if target.width as usize != link.label.width() {
            continue;
        }
        f.buffer_mut()
            .set_style(target, Style::default().fg(BLUE).underlined());
        if row.caret == Some(x) {
            continue;
        }
        links.links.push(VisibleLink {
            x: target.x,
            y: target.y,
            label: link.label.clone(),
            file: link.path.clone(),
            field: bg == SIDE,
        });
    }
    if let Some(x) = row.caret {
        f.buffer_mut().set_style(
            rect(area, x as u16, 0, 1, 1),
            Style::default().fg(BAR).bg(MINT),
        );
    }
}
fn single_line(input: &TextInput, width: usize) -> TextRow<'_> {
    let (before, after) = input.text.split_at(input.cursor);
    // Leave room for the block even when it is over a double-width character.
    let room = width.saturating_sub(2);
    let mut text = if input.masked {
        "•".repeat(before.chars().count().min(room))
    } else {
        tail(before, room)
    };
    let prefix = if !input.masked && before.width() > room {
        '…'.len_utf8()
    } else {
        0
    };
    let offset = if input.masked {
        0
    } else {
        before.len() - (text.len() - prefix)
    };
    let caret = text.width();
    if input.masked {
        text.push_str(&"•".repeat(after.chars().take(width - caret).count()));
    } else {
        text.extend(after.chars().take(width - caret));
    }
    let source = if input.masked {
        ""
    } else {
        &input.text[offset..offset + text.len() - prefix]
    };
    TextRow {
        text,
        offset,
        source,
        caret: Some(caret),
        ..Default::default()
    }
}

fn editor(f: &mut Frame, body: Rect, input: &TextInput, bg: Color, links: &mut Surface) {
    if body.width < 5 || body.height == 0 {
        return;
    }
    let width = (body.width - 4) as usize;
    let lines = match input.mode {
        InputMode::Line => vec![single_line(input, width)],
        InputMode::Area => layout_text(
            &input.text,
            input.images.iter().map(|img| &img.link),
            width,
            Some(input.cursor),
        ),
    };
    let caret = lines.iter().position(|l| l.caret.is_some()).unwrap_or(0);
    let start = window(lines.len(), caret, body.height);
    for (i, l) in lines
        .into_iter()
        .skip(start)
        .take(body.height as usize)
        .enumerate()
    {
        let area = row(body, i as u16);
        line(
            f,
            area,
            vec![fg(if l.caret.is_some() { "> " } else { "  " }, BLUE).bold()],
            bg,
        );
        let field = rect(area, 2, 0, area.width - 2, 1);
        if !input.masked {
            let left = u16::from(input.mode == InputMode::Line && l.offset > 0);
            links.row(
                rect(field, left, 0, field.width, 1),
                Group::Editor,
                l.source,
                l.offset,
                l.wraps,
            );
        }
        text_row(f, field, l, bg, links)
    }
    links.paint_selection(f.buffer_mut(), input);
}
fn pair(lines: &mut Vec<Line<'static>>, width: usize, left: (&str, &str), right: (&str, &str)) {
    let mut row = vec![fg(format!("{:8}", left.0), DIM), fg(safe(left.1), INK)];
    let used = 8 + left.1.width();
    let split = (width / 2).max(used + 3);
    if split + 8 + right.1.width() <= width {
        row.push(fg(" ".repeat(split - used), DIM));
    } else {
        lines.push(Line::from(row));
        row = Vec::new();
    }
    row.extend([fg(format!("{:8}", right.0), DIM), fg(safe(right.1), INK)]);
    lines.push(Line::from(row));
}

// Paragraphs wrap their own spans. Apply emphasis before measuring their
// height, keeping commands in approval prompts completely literal.
fn emphasis_lines(raw: &str, width: usize) -> Vec<Line<'static>> {
    let display = emphasis(raw, width);
    let mut lines = Vec::new();
    let mut offset = 0;
    for text in display.text.split_inclusive('\n') {
        let line = text.trim_end_matches(['\r', '\n']);
        let end = offset + line.len();
        let mut spans = Vec::new();
        let mut cursor = offset;
        let first = display
            .markup
            .styles
            .partition_point(|(r, _)| r.end <= offset);
        for (range, style) in &display.markup.styles[first..] {
            if range.start >= end {
                break;
            }
            let at = offset.max(range.start);
            if cursor < at {
                spans.push(fg(safe(&display.text[cursor..at]), INK));
            }
            cursor = end.min(range.end);
            spans.push(Span::styled(
                safe(&display.text[at..cursor]),
                Style::new().fg(INK).patch(*style),
            ));
        }
        if cursor < end {
            spans.push(fg(safe(&display.text[cursor..end]), INK));
        }
        lines.push(Line::from(spans));
        offset += text.len();
    }
    lines
}

fn request_dialog(
    f: &mut Frame,
    a: Rect,
    app: &App,
    q: &Choice,
    edit: Option<&TextInput>,
    links: &mut Surface,
) {
    let request = &q.request;
    let mut header = if request.approval {
        "Approval requested"
    } else {
        "Needs input"
    }
    .to_owned();
    if app.questions.len() > 1 {
        header.push_str(&format!("    1 of {}", app.questions.len()));
    }
    let width = 78.min(a.width - 2);
    let inner = width - 4;
    let mut lines = vec![Line::default()];
    if let Decision::Worker(id) | Decision::Reply(id) = &q.kind
        && let Some((pi, ti, ai)) = app.b.locate(id)
    {
        let task = &app.b.projects[pi].tasks[ti];
        let agent = &task.agents[ai];
        let m = &agent.model;
        pair(
            &mut lines,
            inner as usize,
            ("Task", &task.title),
            (
                if agent.is_subtask() {
                    "Subtask"
                } else {
                    "Agent"
                },
                &agent.name,
            ),
        );
        pair(
            &mut lines,
            inner as usize,
            ("Model", m.model_name()),
            ("Effort", m.effort_name()),
        );
        lines.push(Line::default());
    }
    let prompt = if request.approval {
        request
            .prompt
            .lines()
            .map(|s| Line::from(fg(safe(s), INK)))
            .collect()
    } else {
        emphasis_lines(&request.prompt, inner as usize)
    };
    for (i, line) in prompt.into_iter().enumerate() {
        lines.push(if i == 0 { line.bold() } else { line });
    }
    lines.push(Line::default());
    if edit.is_none() {
        if request.options.is_empty() {
            lines.push(Line::from(vec![
                fg("[Enter] ", MINT).bold(),
                fg("Write a reply", INK),
            ]));
        } else if request.approval {
            lines.push(Line::from(vec![
                fg("[Y] ", MINT).bold(),
                fg("Yes     ", INK),
                fg("[N] ", GOLD).bold(),
                fg("No     ", INK),
                fg("[O] ", BLUE).bold(),
                fg("Other", INK),
            ]));
        } else {
            for (i, answer) in request.options.iter().enumerate() {
                let key = request
                    .key(i)
                    .map(|c| format!("[{}] ", c.to_ascii_uppercase()))
                    .unwrap_or_else(|| "    ".into());
                let mut line = Line::from(fg(key, BLUE).bold());
                let mut body = emphasis_lines(answer, 0).into_iter();
                if let Some(first) = body.next() {
                    line.spans.extend(first.spans);
                }
                lines.push(line);
                lines.extend(body);
            }
            lines.push(Line::from(vec![fg("[O] ", MINT).bold(), fg("Other", INK)]));
        }
    } else if request.approval {
        lines.push(Line::from(fg(
            "A custom reply declines this request.",
            GOLD,
        )));
    }
    let content = Paragraph::new(lines).wrap(Wrap { trim: false });
    let count = content.line_count(inner);
    let reserve = if edit.is_some() { 5 } else { 1 };
    let available = a.height - reserve - 1;
    let visible = count.min(available as usize) as u16;
    let max = count
        .saturating_sub(visible as usize)
        .min(u16::MAX as usize);
    let start = if edit.is_some() {
        app.question_scroll.get().min(max) as u16
    } else {
        app.question_max.set(max);
        let pos = app.question_scroll.get().min(max);
        app.question_scroll.set(pos);
        pos as u16
    };
    if max > 0 && edit.is_none() {
        header.push_str("    Up / Down to scroll");
    }
    let area = modal(f, a, &header, width, visible + reserve + 1);
    links.panel(area);
    f.render_widget(content.scroll((start, 0)), rect(area, 0, 0, inner, visible));
    if let Some(input) = edit {
        let body = rect(area, 0, visible, inner, reserve);
        editor(f, rect(body, 0, 0, inner, reserve - 2), input, BG, links);
        label(
            f,
            row(body, reserve - 2),
            if app.message.is_empty() {
                "Alt+Enter  Send     Esc  Back"
            } else {
                &app.message
            },
            DIM,
            SIDE,
        );
    }
}
fn dialog(f: &mut Frame, a: Rect, app: &App, links: &mut Surface) {
    if let Some(q) = app.questions.front()
        && app
            .form
            .as_ref()
            .is_none_or(|form| form.kind == FormKind::Other)
    {
        request_dialog(
            f,
            a,
            app,
            q,
            app.form.as_ref().map(|form| &form.input),
            links,
        );
        return;
    }
    if let Some(form) = &app.form {
        let naming = form.kind.has_color();
        let large = matches!(
            form.kind,
            FormKind::Note | FormKind::Plan | FormKind::Feedback
        );
        let body = modal(
            f,
            a,
            &form.title,
            if large { 120 } else { 90 },
            if large {
                a.height - 2
            } else if form.kind == FormKind::Task {
                12
            } else if naming {
                9
            } else {
                7
            },
        );
        links.panel(body);
        let mut first = 1;
        if naming {
            let color = form.color % COLORS.len();
            let mut spans = vec![
                fg("F2  Color  ", DIM),
                fg(COLORS[color], PALETTE[color]).bold(),
            ];
            if matches!(form.kind, FormKind::Subtask | FormKind::Rename) {
                let sym = SYMBOLS[form.symbol % SYMBOLS.len()];
                spans.extend([
                    fg("     F3  Symbol  ", DIM),
                    fg(if sym.is_empty() { "None" } else { sym }, INK),
                ]);
            }
            if form.kind == FormKind::Task {
                let source = if form.model_override.is_some() {
                    "This task only"
                } else if app.cfg.agent_override.is_some() {
                    "Agent Override"
                } else {
                    "Auto · Lead"
                };
                spans.push(fg(format!("     {source}"), DIM));
            }
            line(f, row(body, first), spans, SIDE);
            if form.kind == FormKind::Task {
                let selected = form.starting_model(&app.cfg);
                let provider = app.cfg.providers.get(selected.provider);
                let model = provider.map(|p| p.resolve(selected));
                let name = match (provider, model.as_ref()) {
                    (Some(p), Some(m)) if !m.name.is_empty() => format!("{} / {}", p.name, m.name),
                    (Some(p), _) => format!("Set by {}", p.name),
                    _ => "Missing connection".into(),
                };
                let effort = model.as_ref().map_or("—", Model::effort_name);
                let hint = if form.model_override.is_some() {
                    "   F4  Effort  "
                } else {
                    "   Effort  "
                };
                let room = (body.width as usize).saturating_sub(11 + hint.width() + effort.width());
                first += 1;
                line(
                    f,
                    row(body, first),
                    vec![
                        fg("F3  Model  ", DIM),
                        fg(clip(&name, room), BLUE).bold(),
                        fg(hint, DIM),
                        fg(effort.to_owned(), MINT),
                    ],
                    SIDE,
                );
            }
            first += 2;
        }
        if form.kind == FormKind::Note
            && let Some(agent) = app.b.agent()
        {
            for s in agent.notes.iter().rev().take((body.height / 3) as usize) {
                let source = safe(s);
                let note = emphasis(&source, 0);
                let text = clip(&note.text, body.width as usize);
                let area = row(body, first);
                label(f, area, &text, DIM, SIDE);
                links.marked_row(area, Group::Panel(body), &note.text, 0, false, &note.markup);
                first += 1;
            }
        }
        let field = rect(
            body,
            0,
            first,
            body.width,
            body.height.saturating_sub(first + 2),
        );
        editor(f, field, &form.input, BG, links);
        let voice_hint = format!("{}  Dictate    Esc  Discard test", app.cfg.keys["Dictate"]);
        label(
            f,
            row(body, body.height - 2),
            if form.input.pasting() {
                "Pasting…"
            } else if !app.message.is_empty() {
                &app.message
            } else if form.kind == FormKind::VoiceTest {
                &voice_hint
            } else if matches!(form.kind, FormKind::Task | FormKind::Feedback) {
                "Alt+Enter  Send    Esc  Cancel"
            } else {
                "Alt+Enter  Save    Esc  Cancel"
            },
            if app.message.is_empty() { DIM } else { GOLD },
            SIDE,
        );
    }
}
pub fn draw(f: &mut Frame, app: &App) {
    draw_with_links(f, app, &mut Vec::new())
}
pub fn draw_with_links(f: &mut Frame, app: &App, links: &mut Vec<VisibleLink>) {
    let mut surface = Surface::default();
    draw_surface(f, app, &mut surface);
    *links = surface.links;
}
pub fn draw_surface(f: &mut Frame, app: &App, links: &mut Surface) {
    draw_interactive(f, app, links, None);
}
pub fn draw_interactive(
    f: &mut Frame,
    app: &App,
    links: &mut Surface,
    pointer: Option<&crate::selection::Pointer>,
) -> bool {
    draw_content(f, app, links);
    if let Some(status) = app.voice.status(&app.cfg.keys["Dictate"], spinner(app)) {
        let a = f.area();
        if a.height > 0 {
            label(f, row(a, a.height - 1), format!("  {status}"), MINT, SELECT);
        }
    }
    let mut hovering = false;
    if let Some(pointer) = pointer {
        hovering = pointer.paint_hover(links, f.buffer_mut());
        pointer.paint(f.buffer_mut());
    }
    app.cfg.appearance.scheme.paint(f.buffer_mut());
    hovering
}
fn draw_content(f: &mut Frame, app: &App, links: &mut Surface) {
    *links = Surface::default();
    let a = f.area();
    fill(f, a, BG);
    if a.width < 52 || a.height < 14 {
        label(f, row(a, 0), " Enlarge terminal to 52 × 14", GOLD, BG);
        return;
    }
    if let Some(ship) = &app.shipping {
        submission::draw(f, a, app, ship, links);
        links.finish(f.buffer_mut());
        return;
    }
    if app.screen != Screen::Setup {
        header(f, row(a, 0), app);
        tabs(f, row(a, TAB_ROW), app);
    }
    let body = rect(a, 0, BODY_TOP, a.width, body_height(a.height));
    if let Some(view) = &app.file_view
        && view.program.is_none()
    {
        let title = format!(
            "  {}    {} / {}",
            safe(&view.title),
            view.line + 1,
            view.lines.len().max(1)
        );
        label(f, row(body, 0), title, BLUE, SELECT);
        let height = body.height.saturating_sub(1);
        let start = window(view.lines.len(), view.line, height);
        for (i, text) in view
            .lines
            .iter()
            .enumerate()
            .skip(start)
            .take(height as usize)
        {
            let area = row(body, (i - start + 1) as u16);
            let mut spans = vec![fg(format!(" {:>5}  ", i + 1), DIM)];
            spans.extend(syntax(text, area.width.saturating_sub(8) as usize));
            line(f, area, spans, if i == view.line { SELECT } else { BG });
            links.row(
                rect(area, 8, 0, area.width, 1),
                Group::Code(false),
                text,
                0,
                false,
            );
        }
        label(f, row(a, a.height - 1), "  Esc  Back", DIM, BAR);
        links.finish(f.buffer_mut());
        return;
    }
    match app.screen {
        Screen::Home => home(f, body, app, links),
        Screen::Review => review(f, body, app, links),
        Screen::Models | Screen::Picker => models(f, body, app),
        _ => more(f, body, app, links),
    }
    let mut hints = match app.screen {
        Screen::Connections => connections::hints(app, a.width),
        Screen::Setup => setup_view(f, rect(a, 0, 0, a.width, a.height - 1), app),
        Screen::Home if !app.cfg.setup_complete => "  Enter  Connect an agent    Esc  Menu".into(),
        Screen::Home => format!(
            "  Enter  Reply    {}  Task    {}  Subtask    {}  PrePR    {}  Models    {}  Actions    ?  Keys    Esc  Menu",
            app.cfg.keys["Task"],
            app.cfg.keys["Subtask"],
            app.cfg.keys["Review"],
            app.cfg.keys["Models"],
            app.cfg.keys["Actions"]
        ),
        Screen::Review => {
            let k = &app.cfg.review_keys;
            let action = match &app.rev {
                Some(r) if !r.files_focus && r.at_cursor().is_some() => "Enter  Reply    ",
                Some(r) if !r.files_focus => "Enter  Comment    ",
                _ => "",
            };
            format!(
                "  {action}{}  Submit    {}  Tests    1/2/3  View    {} {}  File    {}  Threads    PgUp/Dn  20 lines    ?  Keys    Esc  Back",
                k["Submit"], k["Toggle tests"], k["Previous"], k["Next"], k["Threads"]
            )
        }
        Screen::Threads => {
            "  a  Reply    x  Resolve / reopen    Enter  Jump    PgUp/Dn  Scroll    Esc  Back"
                .into()
        }
        Screen::Models => "  Enter  Choose model    Left / Right  Effort    Esc  Back".into(),
        Screen::Settings if matches!(app.menu, COLOR_ROW | FONT_ROW) => {
            "  Left / Right  Change    1-6  Choose    Esc  Back".into()
        }
        Screen::Picker if a.width < 78 => "  Up/Down  Move   Enter  Select   Esc  Back".into(),
        Screen::Picker => {
            "  Up/Down  Move    Tab  Group    Enter  Select    Ctrl+R  Refresh    Esc  Back".into()
        }
        _ => "  Up / Down  Navigate    Enter  Select    Esc  Back".into(),
    };
    if !app.message.is_empty() {
        hints = format!("  {}", safe(&app.message))
    } else if let Some(form) = app.composer() {
        let input = &form.input;
        hints = "  Alt+Enter  Send   Esc Cancel".into();
        if a.width >= 63 {
            hints.push_str("   Enter New line");
        }
        if a.width >= 86 && app.screen == Screen::Home {
            hints.push_str("   PgUp/PgDn History");
        }
        if input.pasting() {
            hints = "  Pasting…".into();
        } else if !input.images.is_empty() && a.width >= 104 {
            let count = input.images.len();
            let noun = if input.images.iter().any(|a| a.link.filename.is_some()) {
                "file"
            } else {
                "image"
            };
            hints.push_str(&format!(
                "   {count} {noun}{}",
                if count == 1 { "" } else { "s" }
            ));
        }
    } else if !app.picking_new_task_model() && (app.form.is_some() || !app.questions.is_empty()) {
        hints.clear()
    }
    label(
        f,
        row(a, a.height - 1),
        hints,
        if app.message.is_empty() { DIM } else { GOLD },
        BAR,
    );
    if let Some(view) = &app.file_view
        && let Some(program) = &view.program
    {
        *links = Surface::default();
        let width = 86.min(a.width - 2);
        let path = Paragraph::new(safe(&view.title))
            .fg(GREY)
            .wrap(Wrap { trim: false });
        let count = path.line_count(width - 4);
        let rows = count.min((a.height - 8) as usize) as u16;
        let max = count - usize::from(rows);
        program.scroll_max.set(max);
        let title = if max == 0 {
            "Run this Windows program?"
        } else {
            "Run this Windows program?   Up/Down to scroll"
        };
        let panel = modal(f, a, title, width, rows + 8);
        label(
            f,
            row(panel, 1),
            clip(program.name(), panel.width as usize),
            INK,
            SIDE,
        );
        f.render_widget(
            path.scroll((view.line.min(max) as u16, 0)),
            rect(panel, 0, 2, panel.width, rows),
        );
        label(
            f,
            row(panel, rows + 3),
            "Only run builds you trust.",
            GOLD,
            SIDE,
        );
        line(
            f,
            row(panel, rows + 5),
            vec![
                fg("[Y] ", MINT).bold(),
                fg("Run   ", INK),
                fg("[F] ", BLUE).bold(),
                fg("Show in Explorer   ", INK),
                fg("[Esc] ", DIM).bold(),
                fg("Cancel", INK),
            ],
            SIDE,
        );
        return;
    }
    if !app.picking_new_task_model()
        && app.composer().is_none()
        && (app.form.is_some() || !app.questions.is_empty())
    {
        *links = Surface::default();
        dialog(f, a, app, links)
    }
    links.finish(f.buffer_mut());
}
