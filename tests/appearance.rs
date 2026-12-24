use anyhow::Result;
use cdesk::{
    app::{App, Screen},
    appearance::{Appearance, COLOR_ROW, FONT_ROW, Font, Scheme},
    data::{Settings, Workspace},
    ui,
};
use crossterm::event::{KeyCode as K, KeyEvent, KeyModifiers};
use ratatui::{Terminal, backend::TestBackend, buffer::Buffer, style::Color};
use std::fs;

fn key(app: &mut App, code: K) -> Result<()> {
    app.key(KeyEvent::new(code, KeyModifiers::NONE))
}
fn settings() -> Result<App> {
    let mut a = App::new(Workspace::fixture()?)?;
    key(&mut a, K::Esc)?;
    key(&mut a, K::Enter)?;
    assert_eq!(a.screen, Screen::Settings);
    for _ in 0..COLOR_ROW {
        key(&mut a, K::Down)?;
    }
    assert_eq!(a.settings_items()[a.menu], "Color scheme");
    Ok(a)
}
fn render(a: &App, w: u16, h: u16) -> Result<Buffer> {
    let mut term = Terminal::new(TestBackend::new(w, h))?;
    term.draw(|frame| ui::draw(frame, a))?;
    Ok(term.backend().buffer().clone())
}

#[test]
fn legacy_settings_default_to_phosphor_with_cobalt_font() -> Result<()> {
    let expected = Appearance {
        scheme: Scheme::Phosphor,
        font: Font::DepartureMono,
    };
    assert_eq!(Settings::default().appearance, expected);
    assert_eq!(serde_json::from_str::<Settings>("{}")?.appearance, expected);
    let partial: Settings = serde_json::from_str(r#"{"appearance":{"scheme":"dusk"}}"#)?;
    assert_eq!(partial.appearance.font, expected.font);
    assert_eq!(partial.appearance.scheme, Scheme::Dusk);
    Ok(())
}

#[test]
fn keyboard_preview_is_immediate_independent_and_persists() -> Result<()> {
    let mut a = settings()?;
    // Keep every write in the fixture's private temp directory.
    a.ws.fixture = false;
    key(&mut a, K::Left)?;
    assert_eq!(a.cfg.appearance.scheme, Scheme::Midnight);
    key(&mut a, K::Right)?;
    let green = render(&a, 140, 36)?;
    assert!(green.content.iter().any(|c| c.bg == Color::Rgb(5, 18, 14)));
    key(&mut a, K::Char('3'))?;
    assert_eq!(a.cfg.appearance.scheme, Scheme::Cobalt);
    let blue = render(&a, 140, 36)?;
    assert!(blue.content.iter().any(|c| c.bg == Color::Rgb(16, 27, 97)));
    assert_eq!(a.cfg.appearance.font, Font::DepartureMono);
    key(&mut a, K::Down)?;
    assert_eq!(a.menu, FONT_ROW);
    assert_eq!(a.settings_items()[a.menu], "Font");
    key(&mut a, K::Right)?;
    assert_eq!(a.cfg.appearance.font, Font::IbmPlexMono);
    key(&mut a, K::Char('4'))?;
    let expected = Appearance {
        scheme: Scheme::Cobalt,
        font: Font::JetBrainsMono,
    };
    assert_eq!(a.cfg.appearance, expected);
    assert!(a.save_due.is_some());
    a.save()?;
    let stored: Settings = serde_json::from_slice(&fs::read(a.ws.settings_path())?)?;
    assert_eq!(stored.appearance, expected);
    key(&mut a, K::Esc)?;
    key(&mut a, K::Esc)?;
    assert_eq!(a.screen, Screen::Home);
    assert_eq!(render(&a, 110, 32)?[(2, 4)].fg, Color::Rgb(131, 246, 255));
    Ok(())
}

#[test]
fn every_choice_fits_and_fixture_never_saves() -> Result<()> {
    let mut a = settings()?;
    for row in [COLOR_ROW, FONT_ROW] {
        for n in 0..6 {
            key(&mut a, K::Char((b'1' + n as u8) as char))?;
            let choice = if row == COLOR_ROW {
                Scheme::ALL[n].name()
            } else {
                Font::ALL[n].name()
            };
            for (w, h) in [(112, 26), (52, 14)] {
                let buf = render(&a, w, h)?;
                let text: String = buf.content.iter().map(|cell| cell.symbol()).collect();
                assert!(
                    text.contains(&format!("> {}  {choice}", n + 1)),
                    "{choice} at {w}x{h}"
                );
            }
        }
        key(&mut a, K::Down)?;
    }
    a.save()?;
    assert!(!a.ws.settings_path().exists());
    Ok(())
}
