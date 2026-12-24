//! A terminal can forward a file-manager drop as a single paste or as
//! consecutive printable keys. Do not scan messages or clipboard text.
use crate::clipboard::{self, Paste};
use anyhow::Result;
use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers, MouseEventKind};
use std::{collections::VecDeque, io, path::PathBuf, time::Duration};

fn prefix(s: &str) -> bool {
    let s = s.trim_start_matches(['\'', '"']);
    s.starts_with('/')
        || s.starts_with("file:///")
        || matches!(
            s.as_bytes(),
            [b'a'..=b'z' | b'A'..=b'Z', b':', b'/' | b'\\', ..]
        )
}

pub fn candidate(s: &str) -> bool {
    s.len() <= 64 * 1024 && prefix(s.trim_start())
}

fn local(token: &str) -> Option<PathBuf> {
    let path = if token.starts_with("file:///") {
        let url = url::Url::parse(token).ok()?;
        if url.host_str().is_some() || url.query().is_some() || url.fragment().is_some() {
            return None;
        }
        url.to_file_path().ok()?
    } else {
        PathBuf::from(token)
    };
    let s = path.to_str()?;
    if !path.is_absolute()
        || s.starts_with("\\\\")
        || s.starts_with("//")
        || s.chars().any(char::is_control)
    {
        return None;
    }
    #[cfg(windows)]
    if s[2..].contains(':') {
        return None;
    }
    Some(path)
}

// Parse quotes and escaped spaces without invoking a shell. Every token must
// be an absolute local path. A sentence containing a path stays literal.
fn paths(s: &str) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut token = String::new();
    let mut quote = None;
    let mut chars = s.trim().chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            _ if quote == Some(c) => quote = None,
            '\'' | '"' if quote.is_none() => quote = Some(c),
            '\\' if quote.is_none()
                && matches!(
                    chars.peek(),
                    Some(' ' | '\'' | '"' | '(' | ')' | '[' | ']' | '&' | '#' | '$')
                ) =>
            {
                token.push(chars.next()?);
            }
            _ if c.is_whitespace() && quote.is_none() => {
                if !token.is_empty() {
                    out.push(local(&token)?);
                    token.clear();
                }
            }
            _ => token.push(c),
        }
    }
    if quote.is_some() {
        return None;
    }
    if !token.is_empty() {
        out.push(local(&token)?)
    }
    (!out.is_empty()).then_some(out)
}

pub fn read(text: String) -> Result<Paste> {
    let trimmed = text.trim();
    let Some(paths) = paths(trimmed).or_else(|| local(trimmed).map(|p| vec![p])) else {
        return Ok(Paste::Text(text));
    };
    if paths.iter().any(|p| !p.is_file()) {
        return Ok(Paste::Text(text));
    }
    clipboard::files(paths)
}

fn printable(event: &Event) -> Option<char> {
    if let Event::Key(key) = event
        && key.kind != KeyEventKind::Release
        && !key
            .modifiers
            .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL)
        && let KeyCode::Char(c) = key.code
        && !c.is_control()
    {
        Some(c)
    } else {
        None
    }
}

#[derive(Default)]
pub struct TerminalEvents {
    queued: VecDeque<Event>,
}
impl TerminalEvents {
    pub fn ready(&self, timeout: Duration) -> io::Result<bool> {
        if self.queued.is_empty() {
            event::poll(timeout)
        } else {
            Ok(true)
        }
    }
    fn next(&mut self) -> io::Result<Event> {
        self.queued.pop_front().map_or_else(event::read, Ok)
    }
    pub fn read(&mut self, can_attach: bool) -> io::Result<Event> {
        let first = self.next()?;
        if !can_attach {
            return Ok(first);
        }
        let Some(c) = printable(&first) else {
            return Ok(first);
        };
        if !matches!(c, '/' | '"' | '\'' | 'f') && !(cfg!(windows) && c.is_ascii_alphabetic()) {
            return Ok(first);
        }
        let mut text = c.to_string();
        let mut keys = Vec::new();
        // ConPTY strips the paste boundaries and synthesizes modifier
        // transitions around characters like " and :. A zero-time poll can
        // report no events between them even with more input in the pipe.
        while text.len() < 64 * 1024 {
            let confirmed = prefix(&text);
            if !confirmed {
                let bare = text.trim_start_matches(['\'', '"']);
                if text.len() > 10
                    || !(bare.is_empty()
                        || "file:///".starts_with(bare)
                        || cfg!(windows)
                            && matches!(bare.as_bytes(), [b'a'..=b'z'|b'A'..=b'Z'] | [b'a'..=b'z'|b'A'..=b'Z', b':']))
                {
                    break;
                }
            }
            let timeout = if confirmed && text.len() >= 3 {
                Duration::from_millis(20)
            } else if cfg!(windows) {
                Duration::from_millis(5)
            } else {
                Duration::ZERO
            };
            if !self.ready(timeout)? {
                break;
            }
            let e = self.next()?;
            if matches!(&e,Event::Key(k) if k.kind==KeyEventKind::Release)
                || matches!(&e,Event::Mouse(m) if m.kind == MouseEventKind::Moved)
                || matches!(e, Event::FocusGained | Event::FocusLost)
            {
                continue;
            }
            let Some(ch) = printable(&e) else {
                self.queued.push_front(e);
                break;
            };
            text.push(ch);
            keys.push(e);
        }
        if text.len() > 3 && prefix(&text) {
            return Ok(Event::Paste(text));
        }
        for e in keys.into_iter().rev() {
            self.queued.push_front(e)
        }
        Ok(first)
    }
}
