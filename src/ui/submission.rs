use super::*;
use crate::submission::{ACTIONS, Stage as Step, Submission};

pub(super) fn draw(f: &mut Frame, a: Rect, app: &App, s: &Submission, links: &mut Surface) {
    let heading = match s.stage {
        Step::Choose => "Submit task",
        Step::Consent => "Use the review model?",
        Step::Edit => s.action.label(),
        Step::Checking => "Checking submission",
        Step::Confirm => "Confirm submission",
        Step::Running => "Submitting",
        Step::Result if s.success => "Submitted",
        Step::Result => "Submission stopped",
    };
    let h = if s.stage == Step::Choose {
        (s.entries.len() + 14).min(28) as u16
    } else {
        26
    };
    let p = modal(f, a, &format!("PrePR   {heading}"), 98, h);
    let last = p.height - 1;
    let w = p.width as usize;
    let notice = if !app.message.is_empty() {
        &app.message
    } else {
        &s.notice
    };
    let wide = w >= 67;
    let footer = match s.stage {
        Step::Choose => {
            label(f, row(p, 0), clip(&s.task, w), INK, SIDE);
            label(
                f,
                row(p, 1),
                format!(
                    "{} open threads   {} unviewed   Tests included",
                    s.open,
                    s.unviewed()
                ),
                DIM,
                SIDE,
            );
            let n = last - 9;
            let start = window(s.entries.len(), s.pos, n);
            for (i, e) in s.entries.iter().enumerate().skip(start).take(n as usize) {
                let active = i == s.pos;
                let mark = if e.selected { "[x]" } else { "[ ]" };
                let name = clip(&e.repo, w - 22);
                let total = if e.count == 1 {
                    "1 file".into()
                } else {
                    format!("{} files", e.count)
                };
                line(
                    f,
                    row(p, 3 + (i - start) as u16),
                    vec![
                        fg(if active { "> " } else { "  " }, BLUE),
                        fg(mark, if e.selected { MINT } else { DIM }),
                        fg(
                            format!(
                                "  {name}{}",
                                " ".repeat((w - 20).saturating_sub(name.width()))
                            ),
                            INK,
                        ),
                        fg(total, DIM),
                    ],
                    if active { SELECT } else { SIDE },
                );
            }
            for (i, action) in ACTIONS.iter().enumerate() {
                line(
                    f,
                    row(p, last - 6 + i as u16),
                    vec![
                        fg(format!("[{}] ", (b'A' + i as u8) as char), BLUE).bold(),
                        fg(action.label(), INK),
                    ],
                    SIDE,
                );
            }
            label(
                f,
                row(p, last - 1),
                if notice.is_empty() {
                    "One squash commit per selected repository"
                } else {
                    notice
                },
                GOLD,
                SIDE,
            );
            "Space  Select    A-D  Edit draft    Esc  Back"
        }
        Step::Consent => {
            label(f, row(p, 1), &s.model_name, BLUE, SIDE);
            let provider = &app.cfg.providers[s.model.provider];
            let mut detail =
                "Send the task title and selected diff excerpts to draft the commit and PR text?"
                    .to_string();
            if !provider.url.is_empty() {
                detail += &format!("\n\n{}    API charges may apply.", provider.url)
            } else {
                detail += &format!("\n\nCLI    {}", provider.cli)
            }
            f.render_widget(
                Paragraph::new(detail).fg(INK).wrap(Wrap { trim: false }),
                rect(p, 0, 3, p.width, last - 4),
            );
            "[Y] Use model    [N] Local only    Esc  Back"
        }
        Step::Edit => {
            let e = &s.entries[s.pos];
            let i = s.entries[..=s.pos].iter().filter(|e| e.selected).count();
            let count = s.entries.iter().filter(|e| e.selected).count();
            line(
                f,
                row(p, 0),
                vec![
                    fg(format!("{i}/{count}   "), DIM),
                    fg(clip(&e.repo, w - 9), BLUE).bold(),
                ],
                SIDE,
            );
            let hint = if matches!(
                s.action,
                crate::submission::Action::Pr | crate::submission::Action::Draft
            ) {
                "Commit and PR share this title and description"
            } else {
                "Commit title on line 1, then short bullets"
            };
            label(f, row(p, 1), hint, DIM, SIDE);
            let edit = rect(p, 0, 3, p.width, last - 6);
            fill(f, edit, BG);
            editor(f, edit, &e.input, BG, links);
            let info = if s.busy() {
                format!("{}  {notice}", spinner(app))
            } else {
                notice.to_owned()
            };
            f.render_widget(
                Paragraph::new(info)
                    .fg(if s.busy() { BLUE } else { GOLD })
                    .wrap(Wrap { trim: false }),
                rect(p, 0, last - 3, p.width, 3),
            );
            if count == 1 {
                "Alt+Enter  Preview    Esc  Back"
            } else if wide {
                "Tab / Shift+Tab  Repository    Alt+Enter  Preview all    Esc  Back"
            } else {
                "Tab  Repo   Alt+Enter  Preview all   Esc  Back"
            }
        }
        Step::Checking | Step::Running => {
            label(
                f,
                row(p, 2),
                format!(
                    "{}  {}",
                    spinner(app),
                    if s.stage == Step::Checking {
                        "Checking the diff and task branches"
                    } else {
                        s.action.label()
                    }
                ),
                MINT,
                SIDE,
            );
            if s.stage == Step::Checking {
                "Esc  Back"
            } else {
                "Waiting for Git to finish"
            }
        }
        Step::Confirm | Step::Result => {
            let rows = layout_text(&s.detail, std::iter::empty(), w, None);
            let height = (last - 2) as usize;
            s.scroll_max.set(rows.len().saturating_sub(height));
            let start = s.scroll.min(s.scroll_max.get());
            let more = rows.len() > height;
            for (i, item) in rows.into_iter().skip(start).take(height).enumerate() {
                let area = row(p, i as u16);
                let c = if item.text.starts_with("Push to ") {
                    GOLD
                } else if item.text.starts_with("- ") {
                    GREY
                } else {
                    INK
                };
                label(f, area, &item.text, c, SIDE);
                links.row(area, Group::Panel(p), item.source, 0, item.wraps);
            }
            if !notice.is_empty() {
                label(f, row(p, last - 1), notice, GOLD, SIDE)
            } else if more {
                label(f, row(p, last - 1), "Up / Down  Scroll", DIM, SIDE)
            }
            if s.stage == Step::Confirm {
                if s.action == crate::submission::Action::Commit {
                    "[Y] Squash locally    [N] Edit    Esc  Back"
                } else if s.action == crate::submission::Action::Pr {
                    "[Y] Push and open PR    [N] Edit    Esc  Back"
                } else if s.action == crate::submission::Action::Draft {
                    "[Y] Push and draft PR   [N] Edit    Esc  Back"
                } else {
                    "[Y] Squash and push    [N] Edit    Esc  Back"
                }
            } else if !s.success {
                "Enter  Edit and retry    Esc  Back"
            } else if s.entries.iter().all(|e| e.selected) {
                "C  Complete task    Esc  Return to PrePR"
            } else {
                "Esc  Return to PrePR"
            }
        }
    };
    label(f, row(p, last), footer, BLUE, SIDE);
}
