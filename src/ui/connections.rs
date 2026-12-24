use super::*;

fn harness_action(enabled: bool) -> &'static str {
    if enabled {
        "Disable for harness"
    } else {
        "Enable for harness"
    }
}

pub(super) fn hints(app: &App, width: u16) -> String {
    if let Some(index) = app.connection_model {
        let p = &app.cfg.providers[app.menu];
        let action = p.models.get(index).map_or("Load models", |name| {
            harness_action(!p.harness_excluded.contains(name))
        });
        return if width < 68 {
            format!("  Space  {action}    Left  Back")
        } else {
            format!("  Up/Down  Model    Space  {action}    Left  Providers")
        };
    }
    if width < 76 {
        "  Right  Models    n  Add API    Esc  Back".into()
    } else {
        "  Up/Down  Provider    Right  Models    n  Add API connection    Esc  Back".into()
    }
}

pub(super) fn draw(f: &mut Frame, area: Rect, app: &App) {
    let badge = "Enabled";
    let badge_column = nav_width(area) as usize - 4 - badge.width();
    let items = app
        .cfg
        .providers
        .iter()
        .map(|p| {
            if p.auto {
                let name = clip(&p.name, badge_column - 1);
                format!("{name}{}{badge}", " ".repeat(badge_column - name.width()))
            } else {
                p.name.clone()
            }
        })
        .collect::<Vec<_>>();
    let panel = split_pane(f, area, "Subscriptions & API keys", &items, app.menu);
    let p = &app.cfg.providers[app.menu];
    let api = !p.url.is_empty();
    let (kind, accent) = if api {
        ("API key", LILAC)
    } else {
        ("Subscription", BLUE)
    };
    let width = panel.width as usize;
    let name = clip(&p.name, width.saturating_sub(kind.len() + 5));
    line(
        f,
        row(panel, 0),
        vec![
            fg(name, INK).bold(),
            fg("  ", BG),
            fg(format!(" {kind} "), accent).bg(SELECT).bold(),
        ],
        BG,
    );

    let focused = app.connection_model.is_some();
    let mut actions = Vec::new();
    if !focused {
        if api {
            actions.push(("k", "Save API key"));
        } else if !app.ws.is_fixture() {
            actions.push(("Enter", "Set up or sign in"));
        }
        actions.push(("a", harness_action(p.auto)));
        actions.push(("r", "Refresh models"));
        actions.push(("e", "Edit CLI path"));
        if api {
            actions.push(("u", "Edit API URL"));
        }
    }

    // At minimum size keep every shortcut visible. Right gives the model list
    // the space normally used by setup, paths and endpoint actions.
    let free = (panel.height as usize).saturating_sub(1 + actions.len());
    let fields = if focused {
        1
    } else {
        (2 + usize::from(api)).min(free)
    };
    let space = free.saturating_sub(fields + 1 + p.models.len().clamp(1, 5));
    let mut y = 1 + u16::from(space >= 3);
    let value_width = width.saturating_sub(11);
    if fields >= 1 {
        let (state, explanation) = if p.auto {
            (fg(badge, MINT).bold(), "cdesk can choose this provider")
        } else {
            (
                fg("Disabled", GREY).bold(),
                "Overrides and PrePR still work",
            )
        };
        let mut parts = vec![fg("Harness   ", DIM), state];
        if width >= 20 + explanation.width() {
            parts.push(fg(if p.auto { "   " } else { "  " }, BG));
            parts.push(fg(explanation, DIM));
        }
        line(f, row(panel, y), parts, BG);
        y += 1;
    }
    let mut field = |label: &str, value: &str| {
        line(
            f,
            row(panel, y),
            vec![fg(format!("{label:10}"), DIM), fg(value, INK)],
            BG,
        );
        y += 1;
    };
    if fields >= 2 {
        field("CLI", &tail(&p.cli, value_width));
    }
    if fields >= 3 {
        field("API URL", &clip(&p.url, value_width));
    }

    y += u16::from(!focused && space >= 2);
    for (key, action) in actions {
        if key == "r" && app.refreshing.contains_key(&app.menu) {
            line(
                f,
                row(panel, y),
                vec![
                    fg(format!("   {}   ", spinner(app)), MINT).bg(SELECT),
                    fg("   Refreshing models", MINT),
                ],
                BG,
            );
            y += 1;
            continue;
        }
        let keycap = format!(" {key:^5} ");
        let style = if matches!(key, "k" | "Enter") {
            fg(keycap, BAR).bg(accent).bold()
        } else {
            fg(keycap, BLUE).bg(SELECT).bold()
        };
        let mut parts = vec![style, fg("   ", BG), fg(action, INK)];
        if key == "k" && !p.key_env.is_empty() {
            let hint = format!("  or set {}", safe(&p.key_env));
            if 10 + action.width() + hint.width() <= width {
                parts.push(fg(hint, DIM));
            }
        }
        line(f, row(panel, y), parts, BG);
        y += 1;
    }
    y += u16::from(space >= 1);
    if y < panel.height {
        let area = rect(panel, 0, y, panel.width, panel.height - y);
        model_list(
            f,
            area,
            p,
            app.connection_model,
            app.refreshing.contains_key(&app.menu),
        );
    }
}

fn model_list(f: &mut Frame, area: Rect, p: &Provider, cursor: Option<usize>, loading: bool) {
    let total = p.models.len();
    let selected = p.selected_models().count();
    let info = if total == 0 {
        if loading {
            "Loading…".into()
        } else {
            "Not loaded".into()
        }
    } else {
        format!("{selected}/{total} selected")
    };
    let mut heading = vec![fg("  Models   ", BLUE).bold(), fg(&info, INK)];
    let hint = if cursor.is_none() {
        "    Right  Edit"
    } else {
        "    Space  Toggle"
    };
    if 11 + info.width() + hint.width() <= area.width as usize {
        heading.push(fg(hint, DIM));
    }
    line(
        f,
        row(area, 0),
        heading,
        if cursor.is_some() { SELECT } else { SIDE },
    );
    let height = area.height - 1;
    let start = window(total, cursor.unwrap_or(0), height);
    for (i, name) in p
        .models
        .iter()
        .enumerate()
        .skip(start)
        .take(height as usize)
    {
        let active = cursor == Some(i);
        let checked = !p.harness_excluded.contains(name);
        let bg = if active { SELECT } else { BG };
        let status = if checked { "[x] " } else { "[ ] " };
        let width = area.width as usize - 8;
        line(
            f,
            row(area, (i - start) as u16 + 1),
            vec![
                fg(if active { " > " } else { "   " }, BLUE),
                fg(status, if p.auto && checked { MINT } else { DIM }),
                fg(
                    clip(name, width),
                    if active || checked && p.auto {
                        INK
                    } else {
                        DIM
                    },
                ),
            ],
            bg,
        );
    }
}
