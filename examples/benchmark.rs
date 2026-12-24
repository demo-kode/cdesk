use anyhow::{Result, ensure};
use cdesk::{
    capture::capture,
    review::{Review, publish},
    vcs::{Repo, git},
};
use std::{fs, time::Instant};
fn source(i: usize) -> String {
    (0..if i == 0 { 4369 } else { 109 })
        .map(|n| format!("setting_{n} = '{i}_{}'\n", "a".repeat(39)))
        .collect()
}
fn main() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("tree");
    fs::create_dir(&path)?;
    let run = |args: &[&str]| {
        git(
            &path,
            &[
                &[
                    "-c",
                    "user.name=test",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "core.autocrlf=false",
                    "-c",
                    "commit.gpgSign=false",
                    "-c",
                    "core.hooksPath=disabled",
                ][..],
                args,
            ]
            .concat(),
        )
    };
    run(&["init", "-b", "sample"])?;
    let mixed = !std::env::args().any(|s| s == "--modified");
    let body = (0..158)
        .map(|n| format!("setting_{n} = '{}'\n", "a".repeat(45)))
        .collect::<String>();
    if mixed {
        for i in 0..1550 {
            fs::write(
                path.join(format!("old_{i:04}.py")),
                source(if i < 148 { i } else { 148 + i % 30 }),
            )?;
        }
    } else {
        for i in 0..1855 {
            fs::write(
                path.join(format!("feature_module_{i:04}.py")),
                format!("{body}value = {i}\n"),
            )?;
        }
    }
    run(&["add", "."])?;
    run(&["commit", "-m", "base"])?;
    let base = run(&["rev-parse", "HEAD"])?;
    if mixed {
        for i in 0..1550 {
            let file = path.join(format!("old_{i:04}.py"));
            if i < 148 {
                fs::rename(file, path.join(format!("moved_{i:04}.py")))?;
            } else {
                fs::remove_file(file)?;
            }
        }
        for i in 0..305 {
            fs::write(path.join(format!("new_{i:04}.py")), source(i + 1000))?;
        }
        run(&["add", "-A"])?;
        run(&["commit", "-m", "mixed"])?;
    } else {
        for i in 0..1855 {
            fs::write(
                path.join(format!("feature_module_{i:04}.py")),
                format!("{body}value = {}\n", i + 1),
            )?;
        }
    }
    let start = Instant::now();
    let files = capture(&[Repo {
        name: "sample".into(),
        path: path.clone(),
        base,
        branch: "sample".into(),
        origin: path.clone(),
    }])?;
    let capture = start.elapsed();
    ensure!(files.len() == 1855, "Unexpected file count {}", files.len());
    if mixed {
        for (status, n) in [("D", 1402), ("A", 305), ("R", 148)] {
            ensure!(
                files.iter().filter(|f| f.status == status).count() == n,
                "Wrong mix"
            );
        }
    }
    let db = temp.path().join("reviews.sqlite");
    let start = Instant::now();
    let sid = publish(&db, "sample", &files)?;
    let store = start.elapsed();
    drop(files);
    let start = Instant::now();
    let mut r = Review::open(&db, "sample", sid)?;
    let load = start.elapsed();
    let mut times = vec![];
    for i in 1..1855 {
        let t = Instant::now();
        r.choose(i)?;
        std::hint::black_box(&r.doc.rows);
        times.push(t.elapsed())
    }
    times.sort();
    println!(
        "1855 files   capture {capture:?}   save {store:?}   open {load:?}   select + diff p50 {:?}   p95 {:?}   max {:?}",
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times.last().unwrap()
    );
    Ok(())
}
