use crate::clipboard::{self, DraftImage, Paste};
use anyhow::{Result, ensure};
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers as M};
use std::{
    ops::Range,
    path::Path,
    sync::mpsc::{self, Receiver},
    thread,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InputMode {
    Line,
    Area,
}

/// Editing state belongs to a field, including any clipboard read in flight.
/// Dropping the field cancels delivery and removes unsent temporary images.
pub struct TextInput {
    pub mode: InputMode,
    pub text: String,
    pub cursor: usize,
    anchor: Option<usize>,
    pub masked: bool,
    pub accepts_images: bool,
    pub images: Vec<DraftImage>,
    next_image: usize,
    pending: Option<(Range<usize>, Receiver<Result<Paste>>)>,
    pub(crate) dictation: Option<Range<usize>>,
}

impl TextInput {
    pub fn new(mode: InputMode, text: &str) -> Self {
        let mut input = Self {
            mode,
            text: String::new(),
            cursor: 0,
            anchor: None,
            masked: false,
            accepts_images: false,
            images: Vec::new(),
            next_image: 0,
            pending: None,
            dictation: None,
        };
        input.insert(text);
        input
    }

    pub fn selection(&self) -> Option<Range<usize>> {
        let a = self.anchor?;
        (a != self.cursor).then_some(a.min(self.cursor)..a.max(self.cursor))
    }

    pub fn select(&mut self, start: usize, end: usize) {
        if !self.text.is_char_boundary(start) || !self.text.is_char_boundary(end) {
            return;
        }
        // Selection endpoints cannot split an attachment label.
        let snap = |pos, forward| {
            self.images
                .iter()
                .find(|img| img.link.start < pos && pos < img.end())
                .map_or(pos, |img| if forward { img.end() } else { img.link.start })
        };
        self.anchor = (start != end).then(|| snap(start, start > end));
        self.cursor = snap(end, end > start);
    }

    pub fn deselect(&mut self) {
        self.anchor = None;
    }

    pub fn copy(&mut self, write: impl FnOnce(&str) -> Result<()>) -> Result<()> {
        ensure!(!self.masked, "API keys cannot be copied");
        if let Some(range) = self.selection() {
            write(&self.text[range])?;
            self.deselect();
        }
        Ok(())
    }

    fn insertion(&self) -> Range<usize> {
        self.selection().unwrap_or(self.cursor..self.cursor)
    }

    fn type_text(&mut self, text: &str) {
        let range = self.insertion();
        self.replace(range.start, range.end, text);
    }

    pub fn insert(&mut self, text: &str) {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = match self.mode {
            InputMode::Line => normalized.trim_end_matches('\n'),
            InputMode::Area => &normalized,
        };
        let clean: String = text
            .chars()
            .filter_map(|c| match c {
                '\n' | '\t' if self.mode == InputMode::Line => Some(' '),
                '\n' | '\t' => Some(c),
                _ if c.is_control() => None,
                _ => Some(c),
            })
            .collect();
        if !clean.is_empty() {
            self.type_text(&clean);
        }
    }

    pub fn edit(&mut self, key: KeyEvent) {
        if key.modifiers == M::CONTROL && matches!(key.code, K::Char('a' | 'A')) {
            self.select(0, self.text.len());
            return;
        }
        if key.modifiers.intersects(M::CONTROL | M::ALT) {
            return;
        }
        if matches!(
            key.code,
            K::Left | K::Right | K::Up | K::Down | K::Home | K::End
        ) {
            if key.modifiers.contains(M::SHIFT) {
                self.anchor.get_or_insert(self.cursor);
            } else {
                let range = self.selection();
                self.deselect();
                if let Some(range) = range
                    && matches!(key.code, K::Left | K::Right)
                {
                    self.cursor = if key.code == K::Left {
                        range.start
                    } else {
                        range.end
                    };
                    return;
                }
            }
        }
        if matches!(key.code, K::Backspace | K::Delete) && self.selection().is_some() {
            self.type_text("");
            return;
        }
        match key.code {
            K::Char(c) if !c.is_control() => {
                self.type_text(c.encode_utf8(&mut [0; 4]));
            }
            K::Enter if self.mode == InputMode::Area => self.insert("\n"),
            K::Tab if self.mode == InputMode::Area => self.insert("\t"),
            K::Left | K::Backspace => {
                let before = self
                    .images
                    .iter()
                    .find(|img| img.end() == self.cursor)
                    .map(|img| img.link.start)
                    .or_else(|| {
                        self.text[..self.cursor]
                            .char_indices()
                            .next_back()
                            .map(|(i, _)| i)
                    });
                if let Some(prev) = before {
                    if key.code == K::Backspace {
                        self.replace(prev, self.cursor, "");
                    }
                    self.cursor = prev
                }
            }
            K::Right | K::Delete => {
                let after = self
                    .images
                    .iter()
                    .find(|img| img.link.start == self.cursor)
                    .map(DraftImage::end)
                    .or_else(|| {
                        self.text[self.cursor..]
                            .chars()
                            .next()
                            .map(|c| self.cursor + c.len_utf8())
                    });
                if let Some(next) = after {
                    if key.code == K::Delete {
                        self.replace(self.cursor, next, "");
                    } else {
                        self.cursor = next;
                    }
                }
            }
            K::Home => self.cursor = self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1),
            K::End => {
                self.cursor += self.text[self.cursor..]
                    .find('\n')
                    .unwrap_or(self.text.len() - self.cursor)
            }
            K::Up | K::Down => {
                let start = self.text[..self.cursor].rfind('\n').map_or(0, |i| i + 1);
                let col = self.text[start..self.cursor].chars().count();
                let next = if key.code == K::Up && start > 0 {
                    Some(self.text[..start - 1].rfind('\n').map_or(0, |i| i + 1))
                } else if key.code == K::Down {
                    self.text[self.cursor..]
                        .find('\n')
                        .map(|i| self.cursor + i + 1)
                } else {
                    None
                };
                if let Some(next) = next {
                    self.cursor = next
                        + self.text[next..]
                            .chars()
                            .take_while(|c| *c != '\n')
                            .take(col)
                            .map(char::len_utf8)
                            .sum::<usize>();
                    if let Some(img) = self
                        .images
                        .iter()
                        .find(|img| img.link.start < self.cursor && img.end() > self.cursor)
                    {
                        self.cursor = img.link.start;
                    }
                }
            }
            _ => {}
        }
    }

    fn replace(&mut self, start: usize, end: usize, replacement: &str) {
        self.deselect();
        // Image labels are atomic. Track byte offsets through edits, rather
        // than treating text that looks like a label as an attachment.
        self.images
            .retain(|img| img.link.start < start || img.link.start >= end);
        for img in &mut self.images {
            if img.link.start >= end {
                img.link.start = img.link.start - (end - start) + replacement.len();
            }
        }
        for range in self
            .pending
            .as_mut()
            .map(|(r, _)| r)
            .into_iter()
            .chain(&mut self.dictation)
        {
            if start < range.end && end > range.start {
                // A later edit has already replaced the text at the paste target.
                *range = start..start;
            } else if start < range.start || (start == range.start && range.start < range.end) {
                range.start = range.start - (end - start) + replacement.len();
                range.end = range.end - (end - start) + replacement.len();
            }
        }
        self.text.replace_range(start..end, replacement);
        self.cursor = start + replacement.len();
    }
    fn attach(&mut self, mut image: DraftImage) {
        let start = self.insertion().start;
        image.link.start = start;
        loop {
            self.next_image += 1;
            image.link.label = if let Some(name) = &image.link.filename {
                let short = name
                    .chars()
                    .filter(|c| !c.is_control() && !matches!(c, '[' | ']'))
                    .take(16)
                    .collect::<String>();
                format!("[File #{} {}]", self.next_image, short)
            } else {
                format!("[Image #{}]", self.next_image)
            };
            if !self.text.contains(&image.link.label) {
                break;
            }
        }
        self.type_text(&image.link.label);
        let index = self.images.partition_point(|i| i.link.start < start);
        self.images.insert(index, image);
    }
    pub fn pasting(&self) -> bool {
        self.pending.is_some()
    }
    pub(crate) fn start_dictation(&mut self) {
        self.dictation = Some(self.insertion());
    }
    pub(crate) fn finish_dictation(&mut self, text: &str) {
        let Some(range) = self.dictation.take() else {
            return;
        };
        let text = text.trim();
        if text.is_empty() || self.masked {
            return;
        }
        let mut spoken = String::new();
        let left = &self.text[..range.start];
        let right = &self.text[range.end..];
        if !left.is_empty()
            && !left.ends_with(char::is_whitespace)
            && !left.ends_with(['(', '[', '{', '\'', '’', '/', '-'])
            && !text.starts_with([',', '.', ':', ';', '!', '?'])
        {
            spoken.push(' ');
        }
        spoken.push_str(text);
        if !right.is_empty()
            && !right.starts_with(char::is_whitespace)
            && !right.starts_with([',', '.', ':', ';', '!', '?', ')', ']', '}'])
        {
            spoken.push(' ');
        }
        let (cursor, len) = (self.cursor, self.text.len());
        self.select(range.start, range.end);
        self.insert(&spoken);
        if cursor > range.end {
            self.cursor = self.text.len() - (len - cursor);
        } else if cursor < range.start {
            self.cursor = cursor;
        }
    }

    pub fn paste(&mut self, home: &Path, paste: Paste) -> Result<()> {
        match paste {
            Paste::Text(text) => self.insert(&text),
            attachments => {
                ensure!(
                    self.accepts_images,
                    "This field accepts text only. Attach files in an agent message."
                );
                for img in clipboard::stage_attachments(home, attachments, &self.images)? {
                    self.attach(img);
                }
            }
        }
        Ok(())
    }

    pub fn read_clipboard(&mut self, read: impl FnOnce() -> Result<Paste> + Send + 'static) {
        if self.pasting() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some((self.insertion(), rx));
        thread::spawn(move || {
            let _ = tx.send(read());
        });
    }

    pub fn poll_clipboard(&mut self, home: &Path) -> Option<Result<()>> {
        let (range, rx) = self.pending.as_ref()?;
        let result = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("Clipboard unavailable")),
            Ok(result) => result,
        };
        let (range, cursor, old_len, anchor) =
            (range.clone(), self.cursor, self.text.len(), self.anchor);
        self.pending = None;
        self.select(range.start, range.end);
        let result = result.and_then(|paste| self.paste(home, paste));
        // Keep later keystrokes and cursor movement relative to the pasted text.
        if result.is_err() {
            self.anchor = anchor;
            self.cursor = cursor;
        } else if cursor > range.end {
            self.cursor = self.text.len() - (old_len - cursor);
        } else if cursor < range.start {
            self.cursor = cursor;
        }
        Some(result)
    }
}
