//! Hit testing uses the terminal cells painted by the last frame. Source rows
//! carry the text behind those cells, without prompts, gutters or soft wraps.
use crate::{app::App, input::TextInput, markdown::Markup, ui::VisibleLink};
use anyhow::{Result, ensure};
use crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers as M, MouseButton, MouseEvent, MouseEventKind as Mouse,
};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
};
use regex::Regex;
use std::{
    ffi::OsStr,
    ops::Range,
    path::{Path, PathBuf},
    sync::LazyLock,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use url::Url;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    Editor,
    History,
    Code(bool),
    Panel(Rect),
}

#[derive(Clone)]
struct Row {
    area: Rect,
    group: Group,
    text: String,
    offset: usize,
    wraps: bool,
}
impl Row {
    fn width(&self, c: char, col: usize) -> usize {
        match c {
            '\t' if matches!(self.group, Group::Code(_)) => 4,
            '\t' => 4 - col % 4,
            _ => c.width().unwrap_or(1),
        }
    }
    fn column(&self, byte: usize) -> u16 {
        let cells = self.text[..byte]
            .chars()
            .fold(0, |x, c| x + self.width(c, x));
        self.area.x + cells.min(self.area.width as usize) as u16
    }
    // Clicks on either half of a wide character select the entire character.
    fn byte(&self, x: u16, inclusive: bool) -> usize {
        if x < self.area.x {
            return 0;
        }
        let x = usize::from(x - self.area.x);
        let mut col = 0;
        for (i, c) in self.text.char_indices() {
            let w = self.width(c, col);
            if w > 0 && (col > x || (!inclusive && col + w > x)) {
                return i;
            }
            col += w;
        }
        self.text.len()
    }
    fn span(&self, range: Range<usize>) -> Rect {
        let left = self.column(range.start);
        Rect::new(left, self.area.y, self.column(range.end) - left, 1)
    }
    fn intersection(&self, start: usize, range: &Range<usize>) -> Range<usize> {
        let bound = |pos: usize| pos.saturating_sub(start).min(self.text.len());
        bound(range.start)..bound(range.end)
    }
    fn mark_spans(
        &self,
        markup: &Markup,
        targets: &mut Vec<(Rect, Target)>,
        styles: &mut Vec<(Rect, Style)>,
    ) {
        let start = markup
            .styles
            .partition_point(|(range, _)| range.end <= self.offset);
        for (range, style) in &markup.styles[start..] {
            if range.start >= self.offset + self.text.len() {
                break;
            }
            let rect = self.span(self.intersection(self.offset, range));
            if !rect.is_empty() {
                styles.push((rect, *style));
            }
        }
        let first = markup.links.partition_point(|(r, _)| r.end <= self.offset);
        for (range, target) in &markup.links[first..] {
            if range.start >= self.offset + self.text.len() {
                break;
            }
            let local = self.intersection(self.offset, range);
            if !local.is_empty() {
                let rect = self.span(local);
                if !rect.is_empty() {
                    targets.push((rect, target.clone()));
                }
            }
        }
    }
}

fn highlight(buf: &mut Buffer, rect: Rect) {
    if !rect.is_empty() {
        buf.set_style(
            rect,
            Style::new()
                .bg(Color::Rgb(145, 208, 251))
                .fg(Color::Rgb(10, 25, 40)),
        );
    }
}

#[derive(Default)]
pub struct Surface {
    pub links: Vec<VisibleLink>,
    rows: Vec<Row>,
    targets: Vec<(Rect, Target)>,
    styles: Vec<(Rect, Style)>,
    panels: Vec<Rect>,
}
impl Surface {
    pub(crate) fn panel(&mut self, area: Rect) {
        self.panels.push(area);
    }
    pub(crate) fn row(&mut self, area: Rect, group: Group, text: &str, offset: usize, wraps: bool) {
        if !area.is_empty() {
            self.rows.push(Row {
                area,
                group,
                text: text.into(),
                offset,
                wraps,
            });
        }
    }

    pub(crate) fn marked_row(
        &mut self,
        area: Rect,
        group: Group,
        text: &str,
        offset: usize,
        wraps: bool,
        markup: &Markup,
    ) {
        if !area.is_empty() {
            self.row(area, group, text, offset, wraps);
            self.rows
                .last()
                .unwrap()
                .mark_spans(markup, &mut self.targets, &mut self.styles);
        }
    }
    pub(crate) fn paint_selection(&self, buf: &mut Buffer, input: &TextInput) {
        let Some(range) = input.selection() else {
            return;
        };
        for row in self.rows.iter().filter(|r| r.group == Group::Editor) {
            highlight(buf, row.span(row.intersection(row.offset, &range)));
        }
    }

    // Paragraph wraps at words, sometimes dropping the separating space.
    // Recover that space from the original reply and leave author labels out.
    pub(crate) fn discussion(&mut self, buf: &Buffer, area: Rect, source: &str, markup: &Markup) {
        let start = self.rows.len();
        self.capture(buf, area);
        let mut rest = source;
        for row in &mut self.rows[start..] {
            let Some(tail) = rest.strip_prefix(&row.text) else {
                break;
            };
            row.offset = source.len() - rest.len();
            row.mark_spans(markup, &mut self.targets, &mut self.styles);
            if let Some(next) = tail.strip_prefix('\n') {
                rest = next;
            } else {
                row.wraps = !tail.is_empty();
                let next = tail.trim_start_matches(' ');
                row.text.push_str(&tail[..tail.len() - next.len()]);
                rest = next;
            }
        }
    }

    // Lists, dialogs, headings and other plain widgets can be read directly
    // from the grid. Ratatui leaves a spare cell after wide glyphs.
    fn capture(&mut self, buf: &Buffer, area: Rect) {
        for y in area.top()..area.bottom() {
            let line = Rect::new(area.x, y, area.width, 1);
            if self
                .rows
                .iter()
                .any(|r| r.area.y == y && r.area.intersects(line))
            {
                continue;
            }
            let mut text = String::with_capacity(area.width as usize);
            let mut x = area.left();
            while x < area.right() {
                let symbol = buf[(x, y)].symbol();
                text.push_str(symbol);
                x += symbol.width().max(1) as u16;
            }
            let len = text.trim_end().len();
            text.truncate(len);
            self.rows.push(Row {
                area: line,
                group: Group::Panel(area),
                text,
                offset: 0,
                wraps: false,
            });
        }
    }
    pub(crate) fn finish(&mut self, buf: &mut Buffer) {
        for area in std::mem::take(&mut self.panels) {
            self.capture(buf, area.intersection(buf.area));
        }
        self.capture(buf, buf.area);
        let mut start = 0;
        while start < self.rows.len() {
            let mut end = start + 1;
            while end < self.rows.len()
                && self.rows[end - 1].wraps
                && self.rows[end - 1].area.y + 1 == self.rows[end].area.y
                && self.rows[end].group == self.rows[start].group
            {
                end += 1;
            }
            let lines = &self.rows[start..end];
            let history = lines[0].group == Group::History;
            if lines.len() > 1
                || lines[0].text.contains("://")
                || history && lines[0].text.contains(['/', '\\'])
            {
                let text = lines.iter().map(|r| r.text.as_str()).collect::<String>();
                for (range, target) in plain_targets(&text, history) {
                    if range.end == text.len() && lines.last().is_some_and(|row| row.wraps) {
                        continue; // The link continues beyond the viewport.
                    }
                    let mut base = 0;
                    for line in lines {
                        let span = line.span(line.intersection(base, &range));
                        if !span.is_empty() && !self.targets.iter().any(|(r, _)| r.intersects(span))
                        {
                            self.targets.push((span, target.clone()));
                        }
                        base += line.text.len();
                    }
                }
            }
            start = end;
        }
        for (area, style) in self.styles.drain(..) {
            buf.set_style(area, style);
        }
        for &(span, _) in &self.targets {
            buf.set_style(
                span,
                Style::new()
                    .fg(Color::Rgb(132, 204, 255))
                    .add_modifier(Modifier::UNDERLINED),
            );
        }
    }
    pub fn native_links<'a>(&'a self, home: &'a Path) -> impl Iterator<Item = (Rect, Url)> + 'a {
        let web = self.targets.iter().filter_map(|(r, t)| match t {
            Target::Web(url) => Some((*r, url.clone())),
            _ => None,
        });
        let images = self.links.iter().filter_map(move |link| {
            if !attachment(home, &link.file) {
                return None;
            }
            let area = Rect::new(link.x, link.y, link.label.width() as u16, 1);
            Some((area, Url::from_file_path(&link.file).ok()?))
        });
        web.chain(images)
    }
    fn target(&self, pos: Position) -> Option<Target> {
        if let Some((_, target)) = self.targets.iter().find(|(r, _)| r.contains(pos)) {
            return Some(target.clone());
        }
        self.links
            .iter()
            .find(|link| Rect::new(link.x, link.y, link.label.width() as u16, 1).contains(pos))
            .map(|link| {
                if link.label.starts_with("[File #") {
                    Target::Document(link.file.clone())
                } else {
                    Target::Image(link.file.clone())
                }
            })
    }
}

static WEB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\bhttps?://[^\s<>"'`]+"#).unwrap());

fn web_links(text: &str) -> impl Iterator<Item = (Range<usize>, Url)> + '_ {
    WEB.find_iter(text).filter_map(|m| {
        let mut raw = m
            .as_str()
            .trim_end_matches(['.', ',', ';', ':', '!', '?', '*', '”', '’']);
        while let Some(end) = raw.chars().next_back() {
            let open = match end {
                ')' => '(',
                ']' => '[',
                '}' => '{',
                _ => break,
            };
            if raw.matches(open).count() >= raw.matches(end).count() {
                break;
            }
            raw = raw[..raw.len() - 1].trim_end_matches(['.', ',', ';', ':', '!', '?']);
        }
        let url = web_url(raw)?;
        Some((m.start()..m.start() + raw.len(), url))
    })
}

fn web_url(raw: &str) -> Option<Url> {
    if raw.ends_with('…') || raw.contains('\\') || raw.chars().any(char::is_control) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (matches!(url.scheme(), "https" | "http")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

pub(crate) fn plain_targets(
    text: &str,
    paths: bool,
) -> impl Iterator<Item = (Range<usize>, Target)> + '_ {
    let web = web_links(text).map(|(range, url)| (range, Target::Web(url)));
    web.chain(paths.then(|| source_links(text)).into_iter().flatten())
}

pub(crate) fn inline_target(dest: &str) -> Option<Target> {
    if let Some(url) = web_url(dest) {
        return Some(Target::Web(url));
    }
    // Markdown also permits bare filenames and paths with spaces. The actual
    // file still goes through the task/workspace checks when clicked.
    if crate::file_view::viewer_extension(Path::new(dest)).is_some()
        && !dest.contains("://")
        && !dest.chars().any(char::is_control)
        && !dest.split(['/', '\\']).any(|s| s == "..")
    {
        return Some(Target::Source(dest.replace("%20", " ").into(), 1));
    }
    let (range, file) = source_links(dest).next()?;
    (range == (0..dest.len())).then_some(file)
}
fn source_links(text: &str) -> impl Iterator<Item = (Range<usize>, Target)> + '_ {
    static PATH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r#"(?:^|[\s('"‘\x60])((?:[A-Za-z]:[\\/]|/)?(?:[\w@.+-]+[\\/])+[\w@.+-]+\.[\w-]+)(?:(?::|#L)([0-9]+)(?::[0-9]+)?)?"#
    ).unwrap()
    });
    PATH.captures_iter(text).filter_map(|m| {
        let path = m.get(1)?;
        if path.as_str().split(['/', '\\']).any(|s| s == "..") {
            return None;
        }
        let line = m.get(2).and_then(|n| n.as_str().parse().ok()).unwrap_or(1);
        Some((
            path.start()..m.get(0)?.end(),
            Target::Source(path.as_str().into(), line),
        ))
    })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Web(Url),
    Image(PathBuf),
    Source(PathBuf, usize),
    Document(PathBuf),
}

pub fn attachment(home: &Path, path: &Path) -> bool {
    path.parent() == Some(home.join("attachments").as_path())
        && path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("image-"))
        && matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("png" | "jpg" | "gif" | "webp")
        )
}

impl Target {
    pub fn follow(&self, app: &mut App) -> Result<()> {
        self.follow_with(app, open_external)
    }

    fn follow_with(&self, app: &mut App, open: impl FnOnce(&OsStr) -> Result<()>) -> Result<()> {
        let home = &app.ws.home;
        let value = match self {
            Self::Source(path, line) => {
                return crate::file_view::FileView::open_source(app, path, *line, open);
            }
            Self::Document(path) => {
                ensure!(
                    path.parent() == Some(home.join("attachments").as_path())
                        && path.is_file()
                        && !crate::vcs::linked(path)
                        && path
                            .file_name()
                            .is_some_and(|s| s.to_string_lossy().starts_with("file-")),
                    "Attachment unavailable"
                );
                if crate::file_view::viewer_extension(path).is_some() {
                    return open(path.as_os_str());
                }
                app.file_view = Some(crate::file_view::FileView::read(
                    path,
                    "Attached file".into(),
                    1,
                )?);
                app.dirty = true;
                return Ok(());
            }
            Self::Web(url) => {
                ensure!(
                    matches!(url.scheme(), "http" | "https") && url.has_host(),
                    "Unsupported link"
                );
                url.as_str().as_ref()
            }
            Self::Image(path) => {
                ensure!(
                    attachment(home, path) && path.is_file() && !crate::vcs::linked(path),
                    "Attachment unavailable"
                );
                path.as_os_str()
            }
        };
        open(value)
    }
}

fn open_external(value: &OsStr) -> Result<()> {
    #[cfg(windows)]
    {
        use std::ptr::{null, null_mut};
        use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
        // canonicalize() returns a verbatim path. Windows shell file
        // associations expect a normal drive or UNC path.
        let value = value
            .to_str()
            .ok_or_else(|| anyhow::anyhow!("Invalid link path"))?;
        let value = if let Some(share) = value.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{share}")
        } else {
            value.strip_prefix(r"\\?\").unwrap_or(value).to_owned()
        };
        let value: Vec<_> = value.encode_utf16().chain([0]).collect();
        let status = unsafe {
            ShellExecuteW(
                null_mut(),
                windows_sys::w!("open"),
                value.as_ptr(),
                null(),
                null(),
                SW_SHOWNORMAL,
            )
        };
        ensure!(status as isize > 32, "Could not open link");
    }
    #[cfg(not(windows))]
    {
        use std::process::{Command, Stdio};
        let mut child = Command::new("xdg-open")
            .arg(value)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}

struct Drag {
    anchor: Position,
    rows: Vec<Row>,
    link: Option<Target>,
}

#[derive(Default)]
pub struct Pointer {
    down: Option<Drag>,
    hover: Option<Position>,
    selected: String,
    highlights: Vec<Rect>,
}

impl Pointer {
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    pub fn key(&mut self, key: KeyEvent, write: impl FnOnce(&str) -> Result<()>) -> Result<bool> {
        let selected = !self.highlights.is_empty();
        let copy = selected
            && key.modifiers.contains(M::CONTROL)
            && matches!(key.code, KeyCode::Char('c' | 'C'));
        if copy && !self.selected.is_empty() {
            write(&self.selected)?;
        }
        self.clear();
        Ok(copy || selected && key.code == KeyCode::Esc)
    }

    pub fn paint(&self, buf: &mut Buffer) {
        for &rect in &self.highlights {
            highlight(buf, rect.intersection(buf.area));
        }
    }

    pub fn paint_hover(&self, map: &Surface, buf: &mut Buffer) -> bool {
        let Some(pos) = self.hover else { return false };
        let Some(target) = map.target(pos) else {
            return false;
        };
        let hover = Style::new()
            .fg(Color::Rgb(189, 232, 255))
            .bg(Color::Rgb(34, 72, 103));
        for (rect, link) in &map.targets {
            if *link == target {
                buf.set_style(*rect, hover);
            }
        }
        for link in &map.links {
            let area = Rect::new(link.x, link.y, link.label.width() as u16, 1);
            if area.contains(pos) {
                buf.set_style(area, hover);
            }
        }
        let preview = match target {
            Target::Web(url) => url.to_string(),
            Target::Source(path, _) if crate::file_view::viewer_extension(&path).is_some() => {
                path.display().to_string()
            }
            Target::Source(path, line) => format!("{}:{line}", path.display()),
            Target::Image(path) | Target::Document(path) => path.display().to_string(),
        };
        let mut footer = buf.area;
        footer.y = footer.bottom().saturating_sub(1);
        footer.height = 1;
        if !footer.contains(pos) && footer.width > 4 {
            let preview = preview.replace(char::is_control, " ");
            buf.set_stringn(
                footer.x,
                footer.y,
                format!("  ↗ {preview:<width$}", width = footer.width as usize),
                footer.width.into(),
                hover,
            );
        }
        true
    }

    pub fn mouse(&mut self, event: MouseEvent, map: &Surface, app: &mut App) -> Option<Target> {
        let pos = Position::new(event.column, event.row);
        match event.kind {
            Mouse::Moved if self.down.is_none() => {
                let next = map.target(pos);
                let previous = self.hover.and_then(|old| map.target(old));
                if next != previous {
                    app.dirty = true;
                }
                self.hover = next.map(|_| pos);
            }
            Mouse::Down(MouseButton::Left) => {
                self.clear();
                app.dirty = true;
                if let Some(input) = app.focused_input() {
                    input.deselect();
                }
                let row = map.rows.iter().find(|r| r.area.contains(pos))?;
                let rows = map
                    .rows
                    .iter()
                    .filter(|r| r.group == row.group)
                    .cloned()
                    .collect();
                let link = if event.modifiers.contains(M::CONTROL) {
                    map.target(pos)
                } else {
                    None
                };
                self.down = Some(Drag {
                    anchor: pos,
                    rows,
                    link,
                });
            }
            Mouse::Drag(MouseButton::Left) | Mouse::Up(MouseButton::Left) => {
                let done = matches!(event.kind, Mouse::Up(_));
                let drag = self.down.as_mut()?;
                app.dirty = true;
                if drag.anchor != pos {
                    drag.link = None;
                }
                if done && let Some(target) = drag.link.take() {
                    self.clear();
                    if map.target(pos).as_ref() == Some(&target) {
                        return Some(target);
                    }
                    return None;
                }
                let forward = (drag.anchor.y, drag.anchor.x) <= (pos.y, pos.x);
                let (start, end) = if forward {
                    (drag.anchor, pos)
                } else {
                    (pos, drag.anchor)
                };
                let mut first = None;
                let mut last = 0;
                let mut prev = None;
                self.selected.clear();
                self.highlights.clear();
                for row in &drag.rows {
                    let y = row.area.y;
                    if y < start.y || y > end.y {
                        continue;
                    }
                    let begin = if y == start.y {
                        row.byte(start.x, false)
                    } else {
                        0
                    };
                    let stop = if y == end.y {
                        row.byte(end.x, start != end)
                    } else {
                        row.text.len()
                    };
                    if row.group == Group::Editor {
                        first.get_or_insert(row.offset + begin);
                        last = row.offset + stop;
                    } else if start != end && stop >= begin {
                        if let Some((line, false)) = prev {
                            let blank = if row.group == Group::History {
                                y.saturating_sub(line).max(1)
                            } else {
                                1
                            };
                            self.selected
                                .extend(std::iter::repeat_n('\n', blank as usize));
                        }
                        self.selected.push_str(&row.text[begin..stop]);
                        self.highlights.push(row.span(begin..stop));
                    }
                    prev = Some((y, row.wraps));
                }
                if let Some(begin) = first
                    && let Some(input) = app.focused_input()
                {
                    if forward {
                        input.select(begin, last)
                    } else {
                        input.select(last, begin)
                    }
                }
                if done {
                    self.down = None;
                }
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{clipboard::Paste, data::Workspace};
    use std::fs;

    #[test]
    fn report_links_open_worktree_files_without_replacing_the_draft() -> Result<()> {
        let mut app = App::new(Workspace::fixture()?)?;
        let work = app.ws.task_dir(&app.b.task().unwrap().uid).join("work");
        let dir = "project/packages/worker/services/preview-reports/windows";
        fs::create_dir_all(work.join(dir).join(".artifacts"))?;
        fs::create_dir_all(app.ws.root.join(dir))?;
        fs::write(app.ws.root.join(dir).join("companion-fixture.html"), "old")?;
        fs::write(
            work.join(dir).join("companion-fixture.html"),
            "<html>new</html>",
        )?;
        fs::File::create(work.join(dir).join(".artifacts/companion.png"))?.set_len(3 << 20)?;
        app.paste(Paste::Text("Keep my draft".into()))?;
        let text = format!(
            "[**Open fixture**]({dir}/companion-fixture.html) [Preview]({dir}/.artifacts/companion.png)"
        );
        let display = crate::markdown::display_text(&text, &[], 80);
        assert_eq!(display.text, "Open fixture Preview");
        assert_eq!(display.markup.links.len(), 2);
        for ((_, target), name) in display
            .markup
            .links
            .iter()
            .zip(["companion-fixture.html", ".artifacts/companion.png"])
        {
            let mut opened = None;
            target.follow_with(&mut app, |value| {
                opened = Some(PathBuf::from(value));
                Ok(())
            })?;
            assert_eq!(opened, Some(work.join(dir).join(name).canonicalize()?));
            assert!(app.file_view.is_none());
            assert_eq!(app.focused_input().unwrap().text, "Keep my draft");
        }
        Ok(())
    }

    #[test]
    fn external_viewers_only_receive_valid_files_of_known_types() -> Result<()> {
        let mut app = App::new(Workspace::fixture()?)?;
        for dest in [
            "Report%20One.HTM",
            "diagram.SVG",
            "Image.JPEG",
            "manual.pdf",
        ] {
            let file = app.ws.root.join(dest.replace("%20", " "));
            fs::write(&file, b"\0")?;
            let target = inline_target(dest).unwrap();
            let mut opened = None;
            target.follow_with(&mut app, |value| {
                opened = Some(PathBuf::from(value));
                Ok(())
            })?;
            assert_eq!(opened, Some(file.canonicalize()?));
        }
        let outside = tempfile::Builder::new().suffix(".html").tempfile()?;
        for path in [
            outside.path(),
            Path::new("../escape.png"),
            Path::new("missing.html"),
        ] {
            assert!(
                Target::Source(path.into(), 1)
                    .follow_with(&mut app, |_| panic!("outside workspace"))
                    .is_err()
            );
        }
        for name in ["source.rs", "report.html.cmd", "image.png.ps1"] {
            fs::write(app.ws.root.join(name), "first\nsecond")?;
            Target::Source(name.into(), 2)
                .follow_with(&mut app, |_| panic!("unexpected external launch"))?;
            assert_eq!(app.file_view.take().unwrap().line, 1);
        }
        Ok(())
    }

    #[test]
    fn staged_documents_keep_display_formats_only() -> Result<()> {
        let mut app = App::new(Workspace::fixture()?)?;
        app.paste(Paste::Files(vec![
            ("fixture.HTML".into(), b"<html>".to_vec()),
            ("click.cmd".into(), b"echo sample".to_vec()),
        ]))?;
        let input = app.focused_input().unwrap();
        let html = input.images[0].link.path.clone();
        let script = input.images[1].link.path.clone();
        assert_eq!(html.extension().unwrap(), "html");
        assert_eq!(script.extension().unwrap(), "txt");
        let mut opened = None;
        Target::Document(html.clone()).follow_with(&mut app, |value| {
            opened = Some(PathBuf::from(value));
            Ok(())
        })?;
        assert_eq!(opened, Some(html));
        Target::Document(script).follow_with(&mut app, |_| panic!("script launched"))?;
        assert_eq!(app.file_view.unwrap().lines, ["echo sample"]);
        Ok(())
    }
}
