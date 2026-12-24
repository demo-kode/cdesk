//! Only project the markup cdesk can display. Retaining the source
//! between delimiters preserves whitespace, lists, code and terminal paths.
use crate::{
    data::ImageLink,
    selection::{Target, inline_target},
    ui::BLUE,
};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag, TagEnd};
use ratatui::style::{Modifier, Style};
use std::{borrow::Cow, ops::Range};
mod table;

#[derive(Default)]
pub(crate) struct Markup {
    pub links: Vec<(Range<usize>, Target)>,
    pub styles: Vec<(Range<usize>, Style)>,
}

pub(crate) struct DisplayText<'a> {
    pub text: Cow<'a, str>,
    pub images: Cow<'a, [ImageLink]>,
    pub markup: Markup,
}

pub(crate) fn display_text<'a>(
    raw: &'a str,
    images: &'a [ImageLink],
    width: usize,
) -> DisplayText<'a> {
    project(raw, images, true, width)
}

pub(crate) fn emphasis(raw: &str, width: usize) -> DisplayText<'_> {
    project(raw, &[], false, width)
}

fn project<'a>(
    raw: &'a str,
    images: &'a [ImageLink],
    links: bool,
    width: usize,
) -> DisplayText<'a> {
    let mut out = DisplayText {
        text: Cow::Borrowed(raw),
        images: Cow::Borrowed(images),
        markup: Markup::default(),
    };
    let tables = width > 0 && raw.contains('|') && raw.contains('-') && raw.contains('\n');
    let headings = raw.contains('#') || (raw.contains('\n') && raw.contains(['-', '=']));
    if !tables && !headings && !raw.contains(['*', '_']) && !(links && raw.contains("](")) {
        return out;
    }
    // Keep attachment labels atomic. Mask only the parser input with the
    // same byte length so a filename cannot start or end a style.
    let mut input = Cow::Borrowed(raw);
    for img in images {
        if let Some(tail) = raw.get(img.start..)
            && tail.starts_with(&img.label)
        {
            let range = img.start..img.start + img.label.len();
            input
                .to_mut()
                .replace_range(range, &"x".repeat(img.label.len()));
        }
    }
    let mut rendered = String::new();
    let mut cursor = 0;
    let mut styles = vec![Style::new()];
    let mut heading_end = None;
    let mut link = None;
    let mut image = 0;
    let options = if tables {
        Options::ENABLE_TABLES
    } else {
        Options::empty()
    };
    let mut blocks: Vec<table::Table> = Vec::new();
    // Start and end events enclose the whole construct. Hide only the
    // corresponding delimiter at each event, in source order.
    for (event, range) in Parser::new_ext(&input, options).into_offset_iter() {
        // The last inline event ends before any optional closing hashes
        // or Setext underline. This keeps meaningful hashes such as C#.
        if heading_end.is_some() && !matches!(event, Event::End(TagEnd::Heading(_))) {
            heading_end = Some(range.end);
        }
        // Cell boundaries follow the already projected inline text. Pipes
        // in code blocks and escaped pipes never become column boundaries.
        let removed = cursor - rendered.len();
        let mut fallback_label = None;
        let (hide, next) = match event {
            Event::Start(Tag::Table(align)) => {
                blocks.push(table::Table::new(range.start - removed, align));
                continue;
            }
            Event::Start(Tag::TableCell) => {
                blocks
                    .last_mut()
                    .unwrap()
                    .cells
                    .push(range.start - removed..0);
                continue;
            }
            Event::End(TagEnd::TableCell) => {
                blocks.last_mut().unwrap().cells.last_mut().unwrap().end = range.end - removed;
                continue;
            }
            Event::End(TagEnd::Table) => {
                blocks.last_mut().unwrap().range.end = range.end - removed;
                continue;
            }
            Event::Start(Tag::Heading { .. }) => {
                let block = raw[range.clone()].trim_end_matches(['\r', '\n']);
                let mut start = range.start;
                // Underlined headings have no opening delimiter.
                if !block.contains(['\n', '\r']) {
                    let title = block
                        .trim_start_matches('#')
                        .trim_start_matches([' ', '\t']);
                    start += block.len() - title.len();
                }
                heading_end = Some(start);
                (
                    range.start..start,
                    Some(Style::new().fg(BLUE).add_modifier(Modifier::BOLD)),
                )
            }
            Event::End(TagEnd::Heading(_)) => {
                let end = range.start + raw[range].trim_end_matches(['\r', '\n']).len();
                let content_end = heading_end.take().unwrap().clamp(cursor, end);
                (content_end..end, None)
            }
            Event::Start(Tag::Strong) => (
                range.start..range.start + 2,
                Some(Style::new().add_modifier(Modifier::BOLD)),
            ),
            Event::Start(Tag::Emphasis) => (
                range.start..range.start + 1,
                Some(Style::new().add_modifier(Modifier::ITALIC)),
            ),
            Event::End(TagEnd::Strong) => (range.end - 2..range.end, None),
            Event::End(TagEnd::Emphasis) => (range.end - 1..range.end, None),
            Event::Start(
                Tag::Link {
                    link_type: LinkType::Inline,
                    dest_url,
                    title,
                    ..
                }
                | Tag::Image {
                    link_type: LinkType::Inline,
                    dest_url,
                    title,
                    ..
                },
            ) if links => {
                let source = &raw[range.clone()];
                let Some(close) = source.find("](") else {
                    continue;
                };
                if close <= 1
                    || images.iter().any(|img| range.contains(&img.start))
                    || raw[range.start + close + 2..range.end].contains("](")
                {
                    continue;
                }
                let Some(target) = inline_target(&dest_url) else {
                    continue;
                };
                // Project an image's alt text just like a normal link label.
                let open = if source.starts_with("![") { 2 } else { 1 };
                let start = rendered.len() + range.start - cursor;
                link = Some((start, range.start + close..range.end, target, title));
                (range.start..range.start + open, Some(Style::new()))
            }
            Event::End(TagEnd::Link | TagEnd::Image)
                if link
                    .as_ref()
                    .is_some_and(|(_, suffix, ..)| suffix.end == range.end) =>
            {
                let (start, suffix, target, title) = link.take().unwrap();
                let mut end = rendered.len() + suffix.start - cursor;
                if start == end {
                    // An empty image label still needs a visible click target.
                    let label = if title.trim().is_empty() {
                        "Image".into()
                    } else {
                        title
                    };
                    end += label.len();
                    fallback_label = Some(label);
                }
                out.markup.links.push((start..end, target));
                (suffix, None)
            }
            _ => continue,
        };
        while image < images.len() && images[image].start < hide.end {
            if cursor != rendered.len() {
                out.images.to_mut()[image].start =
                    images[image].start.saturating_sub(cursor - rendered.len());
            }
            image += 1;
        }
        let style = *styles.last().unwrap();
        let start = rendered.len();
        rendered.push_str(&raw[cursor..hide.start]);
        if let Some(label) = fallback_label {
            rendered.push_str(&label);
        }
        if style != Style::new() && start < rendered.len() {
            out.markup.styles.push((start..rendered.len(), style));
        }
        if let Some(layer) = next {
            styles.push(style.patch(layer));
        } else {
            styles.pop();
        }
        cursor = hide.end;
    }
    if cursor > 0 {
        if image < images.len() {
            for img in &mut out.images.to_mut()[image..] {
                img.start = img.start.saturating_sub(cursor - rendered.len());
            }
        }
        rendered.push_str(&raw[cursor..]);
        out.text = Cow::Owned(rendered);
    }
    if blocks.is_empty() {
        out
    } else {
        table::layout(out, blocks, width, links)
    }
}
