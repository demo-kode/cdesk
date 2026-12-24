use anyhow::Result;
use cdesk::{app::App, data::Workspace, preview, ui};
use ratatui::{Terminal, backend::TestBackend};
use std::{hint::black_box, path::PathBuf, time::Instant};

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(args.next().expect("Expected reviews.sqlite"));
    let sid = args
        .next()
        .expect("Expected snapshot number")
        .to_string_lossy()
        .parse()?;
    let mut app = App::new(Workspace::fixture()?)?;
    let mut term = Terminal::new(TestBackend::new(194, 51))?;
    let start = Instant::now();
    preview::load(&mut app, &path, sid)?;
    term.draw(|frame| ui::draw(frame, &app))?;
    let import = start.elapsed();
    let count = app.rev.as_ref().unwrap().visible.len();
    let mut times = Vec::new();
    for i in (1..26.min(count)).chain((26..count).step_by(19)) {
        let start = Instant::now();
        app.rev.as_mut().unwrap().choose(i)?;
        term.draw(|frame| ui::draw(frame, &app))?;
        black_box(term.backend().buffer());
        times.push(start.elapsed())
    }
    times.sort_unstable();
    println!("{count} visible files, read-only import + first frame {import:?}");
    if !times.is_empty() {
        println!(
            "{} switches + 194x51 TestBackend frame, median {:?}, p95 {:?}, max {:?}",
            times.len(),
            times[times.len() / 2],
            times[times.len() * 95 / 100],
            times.last().unwrap()
        )
    }
    Ok(())
}
