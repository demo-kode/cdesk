use super::*;
use crate::{data::save, review::publish};
use std::fs;

fn commit(repo: &Path, message: &str) -> Result<String> {
    vcs::git(repo, &["add", "--", "code.txt", "other.txt"])?;
    vcs::git(
        repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-m",
            message,
        ],
    )?;
    vcs::git(repo, &["rev-parse", "HEAD"])
}

fn reply(id: i64, kind: &str, sha: &str) -> String {
    format!(
        "{PREFIX}{}",
        serde_json::json!({"thread":id,"kind":kind,"body":"Checked the retry.","commit":sha})
    )
}

#[test]
fn publish_requires_a_new_matching_commit_and_changed_snapshot() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let db = dir.join("db");
    let repo = dir.join("work/api");
    fs::create_dir_all(&repo)?;
    vcs::git(&repo, &["init", "-b", "task"])?;
    fs::write(repo.join("code.txt"), "original\n")?;
    fs::write(repo.join("other.txt"), "original\n")?;
    let base = commit(&repo, "base")?;
    let repos = vec![vcs::Repo {
        name: "api".into(),
        path: repo.clone(),
        origin: repo.clone(),
        base,
        branch: "task".into(),
    }];
    save(&dir.join("repos.json"), &repos)?;
    fs::write(repo.join("code.txt"), "review this\n")?;
    fs::write(repo.join("other.txt"), "review that\n")?;
    commit(&repo, "task edits")?;
    let first = publish(&db, "test", &capture::capture(&repos)?)?;
    let mut r = Review::open(&db, "test", first)?;
    r.comment(true, "Please fix the retry")?;
    r.comment(true, "Why retry?")?;
    r.choose(1)?;
    r.comment(true, "Fix the other file")?;
    let mut batch = r.batch(&r.feedback()).unwrap();
    batch.begin(dir)?;
    fs::write(repo.join("code.txt"), "fixed retry\n")?;
    let head = commit(&repo, "review: bound retry (PrePR #1)")?;
    batch.accept(
        &[
            reply(1, "fixed", &head[..9]),
            reply(2, "answer", &head),
            reply(3, "fixed", &head),
        ]
        .join("\n"),
    );
    let second = batch.finish(dir)?.sid;
    assert!(second > first);
    let mut r = Review::open(&db, "test", second)?;
    assert_eq!(r.doc.new.text, "fixed retry\n");
    assert!(r.threads[2].closed && r.threads[2].replies[0].body.contains(&head[..9]));
    assert!(!r.threads[1].closed && r.threads[1].answered());
    assert!(!r.threads[0].closed && r.threads[0].replies[0].body.contains("Still open"));
    assert!(r.feedback().is_empty());
    r.reply(0, Some("Please try again"))?;
    let mut batch = r.batch(&r.feedback()).unwrap();
    batch.begin(dir)?;
    batch.accept(&reply(3, "fixed", &head));
    assert_eq!(batch.finish(dir)?.sid, second);
    r.reload_threads()?;
    assert!(!r.threads[0].closed);
    Ok(())
}

#[test]
fn duplicate_unknown_missing_and_superseded_replies_do_not_complete_threads() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("db");
    let files = capture::sample();
    let sid = publish(&db, "test", &files)?;
    let mut r = Review::open(&db, "test", sid)?;
    for body in ["first", "second", "third", "fourth"] {
        r.comment(true, body)?;
    }
    let mut batch = r.batch(&r.feedback()).unwrap();
    r.reply(0, Some("A newer question"))?;
    r.reply(1, None)?;
    batch.accept(
        &[
            reply(1, "fixed", "fake"),
            reply(1, "answer", ""),
            reply(3, "answer", ""),
            reply(4, "answer", ""),
            reply(5, "answer", ""),
            "Done, resolved all of them".into(),
        ]
        .join("\n"),
    );
    assert!(batch.briefing(true)?.unwrap().contains("Thread #1 "));
    let result = batch.finish(tmp.path())?;
    assert_eq!(result.sid, sid);
    assert_eq!(result.missing, 2);
    r.reload_threads()?;
    assert!(r.threads.iter().all(|t| !t.answered()));
    assert!(r.threads[1].closed);
    let mut batch = r.batch("Thread #1   first").unwrap();
    batch.accept("NEEDS_INPUT\nWhich retry?");
    batch.finish(tmp.path())?;
    r.reload_threads()?;
    assert!(r.threads[3].answered() && !r.threads[3].closed);
    assert!(r.feedback().contains("second") && !r.feedback().contains("first"));
    Ok(())
}

#[test]
fn unchanged_failed_or_superseded_publications_leave_fixes_open() -> Result<()> {
    for attempt in 0..3 {
        let tmp = tempfile::tempdir()?;
        let path = tmp.path().join("db");
        let mut files = capture::sample();
        let sid = publish(&path, "test", &files)?;
        let mut r = Review::open(&path, "test", sid)?;
        r.comment(true, "Add guard")?;
        let mut batch = r.batch(&r.feedback()).unwrap();
        batch.accept(&reply(1, "fixed", "abc1234"));
        let mut latest = sid;
        if attempt == 1 {
            files[1].new = Content::new(b"another agent".to_vec());
            latest = publish(&path, "test", &files)?;
            files[0].new = Content::new(b"fix".to_vec());
        }
        if attempt == 2 {
            files[0].new = Content::new(b"fix".to_vec());
            db(&path)?.execute_batch("CREATE TRIGGER fail BEFORE INSERT ON revs BEGIN SELECT RAISE(ABORT,'failed to publish'); END;")?;
        }
        let res = batch.record(Some(Ok(Publication {
            files,
            verified: HashSet::from([1]),
        })));
        if attempt == 2 {
            assert!(res.is_err());
        } else {
            assert_eq!(res?.sid, latest);
        }
        let r = Review::open(&path, "test", latest)?;
        assert!(!r.threads[0].closed);
    }
    Ok(())
}
