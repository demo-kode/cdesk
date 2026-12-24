use regex::Regex;
use std::sync::LazyLock;

/// Both CLI tool requests and final agent replies use the same chooser.
#[derive(Debug)]
pub struct Request {
    pub prompt: String,
    pub options: Vec<String>,
    pub approval: bool,
}

const KEYS: &str = "abcdefghijklmnpqrstuvwxyz123456789";

/// A final question may follow a report which has its own lists or code.
/// Match the control line only outside Markdown examples.
pub(crate) fn input_block(text: &str) -> Option<(&str, &str)> {
    if !text.contains("NEEDS_INPUT") {
        return None;
    }
    let mut start = 0;
    let mut fence: Option<(char, usize)> = None;
    let mut block = None;
    for line in text.split_inclusive('\n') {
        let s = line.trim();
        if let Some((ch, len)) = fence {
            if s.len() >= len && s.chars().all(|c| c == ch) {
                fence = None;
            }
        } else if let Some(ch @ ('`' | '~')) = s.chars().next() {
            let n = s.chars().take_while(|c| *c == ch).count();
            if n >= 3 {
                fence = Some((ch, n));
            }
        } else if s == "NEEDS_INPUT" && !line.starts_with("    ") && !line.starts_with('\t') {
            let question = text[start + line.len()..].trim();
            if !question.is_empty() {
                block = Some((text[..start].trim_end(), question));
            }
        }
        start += line.len();
    }
    block
}

impl Request {
    pub(crate) fn for_lead(&self) -> String {
        let mut result = self.prompt.clone();
        for option in &self.options {
            result.push_str("\n- ");
            result.push_str(option);
        }
        result
    }

    pub fn approval(prompt: String) -> Self {
        Self {
            prompt,
            options: vec!["Yes".into(), "No".into()],
            approval: true,
        }
    }

    pub fn question(prompt: String, options: Vec<String>) -> Self {
        if options.is_empty() {
            return Self::from_text(&prompt);
        }
        Self {
            prompt,
            options,
            approval: false,
        }
    }

    pub fn from_text(text: &str) -> Self {
        // Only turn one coherent list into answers. Multiple lists or code
        // blocks are safer to leave intact for a free-form reply.
        static ITEM: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
                r"^\s*(?:[-*+•–]\s+|(?:\([a-zA-Z0-9]\)|(?:[a-zA-Z]|\d{1,2})[).:])\s+)(\S.*)$",
            )
            .unwrap()
        });
        let mut body = Vec::new();
        let mut options = Vec::new();
        let mut ended = false;
        let mut ambiguous = false;
        for line in text.lines() {
            let line = line.trim_end();
            if let Some(hit) = ITEM.captures(line) {
                ambiguous |= ended;
                options.push(hit[1].to_owned());
            } else if !line.is_empty() && line.starts_with("  ") && !ended && !options.is_empty() {
                let prev = options.last_mut().unwrap();
                prev.push(' ');
                prev.push_str(line.trim());
            } else {
                ended |= !options.is_empty() && !line.is_empty();
                body.push(line);
            }
        }
        let mut prompt = text.trim().to_owned();
        if (2..=KEYS.len()).contains(&options.len()) && !ambiguous && !text.contains("```") {
            prompt = body.join("\n").trim().to_owned();
            if prompt.is_empty() {
                prompt = "Which option should I use?".into();
            }
        } else {
            options.clear();
            let lower = prompt.to_lowercase();
            if lower.contains("yes/no") || lower.contains("y/n") || lower.starts_with("should ") {
                options = vec!["Yes".into(), "No".into()];
            }
        }
        Self {
            prompt,
            options,
            approval: false,
        }
    }

    pub fn key(&self, i: usize) -> Option<char> {
        if self.options.len() == 2
            && self.options[0].eq_ignore_ascii_case("yes")
            && self.options[1].eq_ignore_ascii_case("no")
        {
            return ['y', 'n'].get(i).copied();
        }
        KEYS.as_bytes().get(i).map(|c| *c as char)
    }
}
