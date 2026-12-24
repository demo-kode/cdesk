//! Read a 0.20.1 snapshot using SQLite read-only mode. Edits belong only to the fixture.
use crate::{
    app::{App, Screen},
    capture::{Change, Content},
    data::{Agent, Model, Project, Task},
    review,
};
use anyhow::Result;
use rusqlite::{Connection, OpenFlags};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
struct Snapshot {
    title: String,
    repos: Vec<Repository>,
}
#[derive(Deserialize)]
struct Repository {
    name: String,
    files: Vec<Source>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    path: String,
    old_path: Option<String>,
    status: String,
    old: Option<String>,
    new: Option<String>,
    note: Option<String>,
}

pub fn load(app: &mut App, path: &Path, sid: i64) -> Result<()> {
    anyhow::ensure!(app.ws.is_fixture(), "Preview needs an isolated workspace");
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let payload: Vec<u8> = db.query_row(
        "SELECT CAST(payload AS BLOB) FROM snapshots WHERE id=?",
        [sid],
        |r| r.get(0),
    )?;
    let s: Snapshot = serde_json::from_slice(&payload)?;
    drop(payload);
    drop(db);
    let mut files = Vec::new();
    for repo in s.repos {
        for f in repo.files {
            let mut old = Content::new(f.old.unwrap_or_default().into_bytes());
            if f.note.is_some_and(|s| !s.is_empty()) {
                old.note = "No text preview available"
            }
            files.push(Change {
                repo: repo.name.clone(),
                old_path: f.old_path.unwrap_or_else(|| f.path.clone()),
                path: f.path,
                status: f.status,
                old,
                new: Content::new(f.new.unwrap_or_default().into_bytes()),
                mode: String::new(),
            });
        }
    }
    let mut task = Task::new(s.title, Model::default());
    task.agents = vec![Agent::new("Preview", Model::default())];
    let db = app.ws.db();
    let revision = review::publish(&db, &task.uid, &files)?;
    task.snapshot = Some(revision);
    task.dirty = false;
    app.rev = Some(review::Review::open(&db, &task.uid, revision)?);
    app.b.projects = vec![Project {
        name: "Preview".into(),
        tasks: vec![task],
        ..Default::default()
    }];
    app.screen = Screen::Review;
    app.message = "Isolated preview. Comments and feedback are temporary.".into();
    Ok(())
}
