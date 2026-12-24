//! Arrange projected Markdown cells in terminal columns. All generated spaces
//! and line breaks exist only in the display copy of the message.
use super::{DisplayText, ImageLink, Markup};
use crate::ui::{BLUE, SELECT, SIDE};
use pulldown_cmark::Alignment;
use ratatui::style::{Modifier, Style};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;

pub(super) struct Table {
    pub range: Range<usize>,
    pub cells: Vec<Range<usize>>,
    align: Vec<Alignment>,
}

impl Table {
    pub fn new(start: usize, align: Vec<Alignment>) -> Self {
        Self {
            range: start..start,
            cells: Vec::new(),
            align,
        }
    }
}

pub(super) fn layout(
    mut source: DisplayText<'_>,
    tables: Vec<Table>,
    width: usize,
    links: bool,
) -> DisplayText<'_> {
    // Once a cell wraps, each fragment can be next to a different column.
    // Recognize bare links here while we still have the complete destination.
    if links {
        let mut plain = Vec::new();
        for r in tables.iter().flat_map(|t| &t.cells) {
            let cell = &source.text[r.clone()];
            if !cell.contains(['/', '\\']) {
                continue;
            }
            for (span, target) in crate::selection::plain_targets(cell, true) {
                let range = r.start + span.start..r.start + span.end;
                let first = source
                    .markup
                    .links
                    .partition_point(|(s, _)| s.end <= range.start);
                if !source
                    .markup
                    .links
                    .get(first)
                    .is_some_and(|(s, _)| s.start < range.end)
                {
                    plain.push((range, target));
                }
            }
        }
        if !plain.is_empty() {
            plain.sort_by_key(|(r, _)| r.start);
            let mut end = 0;
            for (r, target) in plain {
                if r.start >= end {
                    end = r.end;
                    source.markup.links.push((r, target));
                }
            }
            source.markup.links.sort_by_key(|(r, _)| r.start);
        }
    }
    let mut out = Writer {
        source: &source,
        text: String::with_capacity(source.text.len()),
        markup: Markup::default(),
        images: Vec::new(),
    };
    let mut pos = 0;
    for table in tables {
        if width < 6 || table.align.is_empty() || table.cells.is_empty() {
            continue;
        }
        out.copy(pos..table.range.start, Style::new());
        out.table(&table, width);
        pos = table.range.end;
        if !source.text[..pos].ends_with('\n') {
            out.text.pop();
        }
    }
    out.copy(pos..source.text.len(), Style::new());
    DisplayText {
        text: out.text.into(),
        markup: out.markup,
        images: out.images.into(),
    }
}

// Long descriptions give up space first. Once short columns have their
// natural width they stay fixed, even if the terminal gets much wider.
fn fit(widths: &mut [usize], space: usize) {
    if widths.iter().sum::<usize>() <= space {
        return;
    }
    let (mut low, mut high) = (1, space);
    while low < high {
        let mid = (low + high).div_ceil(2);
        if widths.iter().map(|w| mid.min(*w)).sum::<usize>() <= space {
            low = mid;
        } else {
            high = mid - 1
        }
    }
    let mut spare = space - widths.iter().map(|w| low.min(*w)).sum::<usize>();
    for w in widths {
        if *w > low {
            *w = low + usize::from(spare > 0);
            spare = spare.saturating_sub(1);
        }
    }
}

fn cells(text: &str) -> impl Iterator<Item = (usize, char, usize)> + '_ {
    text.char_indices().map(move |(i, c)| {
        let w = if c == '\\' && text[i..].starts_with("\\|") {
            0
        } else {
            c.width().unwrap_or(1)
        };
        (i, c, w)
    })
}
fn measure(text: &str) -> usize {
    cells(text).map(|(_, _, w)| w).sum()
}

// Prefer whole words. Split a long unbroken value at a character boundary
// only when it cannot fit on a line by itself.
fn wrap(text: &str, range: Range<usize>, width: usize) -> Vec<Range<usize>> {
    let mut start = range.start;
    let mut lines = Vec::new();
    while start < range.end {
        let rest = &text[start..range.end];
        let mut used = 0;
        let mut split = None;
        let mut end = rest.len();
        for (i, c, w) in cells(rest) {
            if c.is_whitespace() && i > 0 {
                split = Some(i);
            }
            if used + w > width && i > 0 {
                end = split.unwrap_or(i);
                break;
            }
            used += w;
        }
        lines.push(start..start + rest[..end].trim_end().len());
        start = range.end - rest[end..].trim_start().len();
    }
    lines
}

struct Writer<'a> {
    source: &'a DisplayText<'a>,
    text: String,
    markup: Markup,
    images: Vec<ImageLink>,
}

impl Writer<'_> {
    fn style(&mut self, range: Range<usize>, style: Style) {
        if range.is_empty() || style == Style::new() {
            return;
        }
        if let Some((last, old)) = self.markup.styles.last_mut()
            && *old == style
            && last.end == range.start
        {
            last.end = range.end;
        } else {
            self.markup.styles.push((range, style));
        }
    }
    fn pad(&mut self, n: usize, style: Style) {
        let start = self.text.len();
        self.text.extend(std::iter::repeat_n(' ', n));
        self.style(start..self.text.len(), style);
    }
    // A wrapped cell may be emitted between parts of a different cell.
    // Translate each fragment separately so links and emphasis follow it.
    fn copy(&mut self, part: Range<usize>, base: Style) {
        if part.is_empty() {
            return;
        }
        let dest = self.text.len();
        self.text.push_str(&self.source.text[part.clone()]);
        let map = |r: &Range<usize>| {
            dest + (r.start.max(part.start) - part.start)..dest + (r.end.min(part.end) - part.start)
        };
        let marks = &self.source.markup;
        let mut cursor = dest;
        let first = marks.styles.partition_point(|(r, _)| r.end <= part.start);
        for (r, style) in &marks.styles[first..] {
            if r.start >= part.end {
                break;
            }
            let span = map(r);
            self.style(cursor..span.start, base);
            cursor = span.end;
            self.style(span, base.patch(*style));
        }
        self.style(cursor..self.text.len(), base);
        let first = marks.links.partition_point(|(r, _)| r.end <= part.start);
        for (r, target) in &marks.links[first..] {
            if r.start >= part.end {
                break;
            }
            self.markup.links.push((map(r), target.clone()));
        }
        for img in self
            .source
            .images
            .iter()
            .filter(|img| part.contains(&img.start))
        {
            let mut img = img.clone();
            img.start = dest + (img.start - part.start);
            self.images.push(img);
        }
    }
    fn cell(&mut self, part: Range<usize>, style: Style) {
        let mut start = part.start;
        for (i, c, w) in cells(&self.source.text[part.clone()]) {
            if c == '\\' && w == 0 || c == '\t' {
                self.copy(start..part.start + i, style);
                if c == '\t' {
                    self.pad(1, style)
                }
                start = part.start + i + 1;
            }
        }
        self.copy(start..part.end, style);
    }
    fn table(&mut self, table: &Table, width: usize) {
        let n = table.align.len();
        let mut widths = vec![1; n];
        let ranges = table
            .cells
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let text = &self.source.text[r.clone()];
                let start = r.end - text.trim_start().len();
                let value = text.trim();
                widths[i % n] = widths[i % n].max(measure(value));
                start..start + value.len()
            })
            .collect::<Vec<_>>();
        let space = width.saturating_sub(2 + 3 * (n - 1));
        let stack = ranges.len() > n && widths.iter().map(|w| (*w).min(8)).sum::<usize>() > space;
        let heading = Style::new().fg(BLUE).add_modifier(Modifier::BOLD);
        if stack || space < 2 * n {
            // Narrow terminals: keep each value with its own label.
            let (labels, data) = ranges.split_at(n);
            let body = if data.is_empty() { labels } else { data };
            let keys = labels
                .iter()
                .map(|r| measure(&self.source.text[r.clone()]))
                .max()
                .unwrap_or(1)
                .max(2);
            // A value needs room for a short phrase, even in stacked mode.
            let across = keys + 18 <= width && !data.is_empty();
            for (index, row) in body.chunks(n).enumerate() {
                let base = if index % 2 == 0 {
                    Style::new().bg(SIDE)
                } else {
                    Style::new()
                };
                for (key, value) in labels.iter().zip(row) {
                    if across {
                        self.row(
                            &[key.clone(), value.clone()],
                            &[keys, width - keys - 4],
                            &[Alignment::Left; 2],
                            base,
                            true,
                        );
                    } else {
                        if !data.is_empty() {
                            self.row(
                                std::slice::from_ref(key),
                                &[width - 2],
                                &[Alignment::Left],
                                base.patch(heading),
                                false,
                            );
                        }
                        self.row(
                            std::slice::from_ref(value),
                            &[width - 2],
                            &[Alignment::Left],
                            base,
                            false,
                        );
                    }
                }
            }
            return;
        }
        fit(&mut widths, space);
        for (index, row) in ranges.chunks(n).enumerate() {
            let style = match index {
                0 => heading.bg(SELECT),
                i if i % 2 == 0 => Style::new().bg(SIDE),
                _ => Style::new(),
            };
            self.row(row, &widths, &table.align, style, false);
        }
    }
    fn row(
        &mut self,
        row: &[Range<usize>],
        widths: &[usize],
        align: &[Alignment],
        base: Style,
        labels: bool,
    ) {
        let lines = row
            .iter()
            .zip(widths)
            .map(|(r, &w)| wrap(&self.source.text, r.clone(), w))
            .collect::<Vec<_>>();
        let height = lines.iter().map(Vec::len).max().unwrap_or(0).max(1);
        for y in 0..height {
            self.pad(1, base);
            for (i, column) in lines.iter().enumerate() {
                if i != 0 {
                    self.pad(if labels { 2 } else { 3 }, base)
                }
                let Some(part) = column.get(y) else {
                    self.pad(widths[i], base);
                    continue;
                };
                let extra = widths[i].saturating_sub(measure(&self.source.text[part.clone()]));
                let inset = match align[i] {
                    Alignment::Right => extra,
                    Alignment::Center => extra / 2,
                    _ => 0,
                };
                self.pad(inset, base);
                self.cell(
                    part.clone(),
                    if labels && i == 0 {
                        base.fg(BLUE).add_modifier(Modifier::BOLD)
                    } else {
                        base
                    },
                );
                self.pad(extra - inset, base);
            }
            self.pad(1, base);
            self.text.push('\n');
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::markdown::display_text;
    use unicode_width::UnicodeWidthStr;
    #[test]
    fn widths_and_wrapping() {
        let raw = "Before\n\n| Asset | Design |\n|---|---|\n| Ferry | Dark silhouette with illuminated windows |\n| Reflection | Inverted, translucent teal ferry |\n| Landing | Golden ring |\n\nAfter";
        for width in [92, 33, 16] {
            let view = display_text(raw, &[], width);
            assert!(view.text.lines().all(|l| l.width() <= width));
            assert!(view.text.starts_with("Before\n\n"));
            assert!(view.text.ends_with("\n\nAfter"));
            assert!(!view.text.contains('|'));
            for word in [
                "Asset",
                "Design",
                "Ferry",
                "windows",
                "Reflection",
                "Inverted,",
                "Landing",
                "Golden",
            ] {
                assert!(view.text.contains(word), "{word}");
            }
        }
    }
    #[test]
    fn tables_keep_inline_markup_and_surrounding_links() {
        let raw = "A [link](https://example.com/start)\n\nKey | Value\n:---|---:\n**a** | [*one two three four*](https://example.com/doc)\n語 | red\\|blue\n\n**end** [last](https://example.com/end)";
        let d = display_text(raw, &[], 22);
        assert!(d.text.contains("red|blue"));
        assert!(d.text.ends_with("end last"));
        let labels = d
            .markup
            .links
            .iter()
            .map(|(r, _)| d.text[r.clone()].to_string())
            .collect::<Vec<_>>();
        assert_eq!(labels.join(" "), "link one two three four last");
        assert!(labels.len() > 3);
        assert!(d.text.lines().all(|l| l.width() <= 22));
    }
    #[test]
    fn multiple_tables_do_not_rewrite_code_or_drop_content() {
        let raw = "Before\n\n|id|name|\n|--|--|\n|1|one|\n\n~~~\n|id|name|\n|--|--|\n|2|two|\n~~~\n\nA | B\n--|--\n3 | three\n4 | \n\nAfter";
        let d = display_text(raw, &[], 40);
        assert_eq!(d.text.matches("|--|--|").count(), 1);
        assert!(d.text.contains("|2|two|"));
        assert!(d.text.contains("three"));
        assert!(d.text.ends_with("\n\nAfter"));
        assert!(!d.text.contains("3 |"));
    }
    #[test]
    fn split_plain_url_and_path_keep_their_full_targets() {
        use crate::selection::Target;
        let raw = "| Key | Destination |\n|--|--|\n| docs | https://example.com/one/very/long/link |\n| src | order-worker/src/dispatch.rs:61 |";
        let d = display_text(raw, &[], 24);
        let mut url = String::new();
        let mut path = String::new();
        for (r, t) in &d.markup.links {
            match t {
                Target::Web(u) => {
                    assert_eq!(u.as_str(), "https://example.com/one/very/long/link");
                    url += &d.text[r.clone()];
                }
                Target::Source(p, n) => {
                    assert_eq!(p.to_string_lossy(), "order-worker/src/dispatch.rs");
                    assert_eq!(*n, 61);
                    path += &d.text[r.clone()];
                }
                _ => unreachable!(),
            }
        }
        assert_eq!(url, "https://example.com/one/very/long/link");
        assert_eq!(path, "order-worker/src/dispatch.rs:61");
    }
}
