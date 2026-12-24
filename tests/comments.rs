use anyhow::Result;
use cdesk::{
    capture::{Change, Content},
    review::{Review, publish},
};

fn change(repo: &str, path: &str, text: &str) -> Change {
    Change {
        repo: repo.into(),
        path: path.into(),
        old_path: path.into(),
        status: "M".into(),
        old: Content::new(b"base\n".to_vec()),
        new: Content::new(text.as_bytes().to_vec()),
        ..Default::default()
    }
}

fn comment(review: &mut Review, line: u32, text: &str) -> Result<()> {
    let index = review.doc.slots.iter().position(|s| s.new == line).unwrap();
    review.doc.reveal(review.mode, index);
    assert_eq!(review.doc.anchor(), ("new", line));
    review.comment(false, text)
}

#[test]
fn typing_during_publication_tracks_the_original_line_across_snapshots() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("reviews.sqlite");
    let first = publish(&db, "job", &[change("api", "code", "target\nremoved\n")])?;
    let mut draft = Review::open(&db, "job", first)?;
    publish(&db, "job", &[change("api", "code", "new\ntarget\n")])?;
    let last = publish(
        &db,
        "job",
        &[change("api", "code", "new\nmore\ntarget\nremoved\n")],
    )?;
    comment(&mut draft, 1, "still visible")?;
    comment(&mut draft, 2, "removed and reintroduced")?;
    let current = Review::open(&db, "job", last)?;
    assert_eq!(current.threads[1].line, 3);
    assert_eq!(current.threads[1].sid, last);
    assert!(current.threads[0].outdated);
    Ok(())
}
#[test]
fn one_thread_follows_moves_across_refreshes_and_keeps_its_replies() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("reviews.sqlite");
    let other = change("other", "code", "target\n");
    let first = publish(&db, "job", &[change("api", "code", "start\ntarget\nend\n")])?;
    let mut r = Review::open(&db, "job", first)?;
    comment(&mut r, 2, "check this")?;
    r.reply(0, Some("especially retries"))?;
    let id = r.threads[0].id;
    r.viewed()?;
    let updated = [
        other.clone(),
        change("api", "code", "header\r\nstart\r\ntarget\r\nend\r\n"),
    ];
    let second = publish(&db, "job", &updated)?;
    assert_eq!(publish(&db, "job", &updated)?, second);
    let mut next = Review::open(&db, "job", second)?;
    assert_eq!(next.files[0].comments, 0);
    assert_eq!(next.files[1].comments, 1);
    assert!(!next.files[1].viewed);
    next.choose(1)?;
    assert!(next.highlights.contains_key(&("new", 3)));
    assert_eq!(next.threads[0].id, id);
    assert!(next.feedback().contains("api/code  new 3"));
    next.reply(0, Some("reply after refresh"))?;

    let mut renamed = change("api", "renamed", "target\nheader\nstart\nend\n");
    renamed.status = "R".into();
    renamed.old_path = "code".into();
    let third = publish(&db, "job", &[renamed, other.clone()])?;
    let mut r = Review::open(&db, "job", third)?;
    assert_eq!(r.threads.len(), 1);
    assert_eq!(r.threads[0].id, id);
    assert_eq!(r.threads[0].line, 1);
    assert_eq!(r.feedback().matches("check this").count(), 1);
    assert!(r.feedback().contains("api/renamed  new 1"));
    assert!(
        r.feedback()
            .contains("especially retries\nreply after refresh")
    );
    assert_eq!(Review::open(&db, "job", first)?.threads[0].line, 2);
    assert_eq!(Review::open(&db, "job", second)?.threads[0].line, 3);
    r.reply(0, None)?;
    let fourth = publish(&db, "job", &[other, change("api", "renamed", "target\n")])?;
    let r = Review::open(&db, "job", fourth)?;
    assert_eq!(r.threads.len(), 1);
    assert_eq!(r.threads[0].status(), "Done");
    assert_eq!(r.threads[0].sid, first);
    assert!(r.feedback().is_empty());
    assert_eq!(r.files[1].comments, 0);
    Ok(())
}

#[test]
fn changed_and_deleted_lines_keep_original_context_without_entering_feedback() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("reviews.sqlite");
    let original = change("api", "code", "one\ntwo\nthree\n");
    let first = publish(&db, "job", std::slice::from_ref(&original))?;
    let mut r = Review::open(&db, "job", first)?;
    comment(&mut r, 1, "changed")?;
    comment(&mut r, 2, "deleted")?;
    comment(&mut r, 3, "still here")?;
    r.comment(true, "file note")?;
    let next = publish(&db, "job", &[change("api", "code", "ONE\nthree\n")])?;
    let r = Review::open(&db, "job", next)?;
    assert_eq!(r.files[0].comments, 2);
    assert_eq!(r.threads[0].side, "file");
    assert_eq!(r.threads[1].line, 2);
    assert!(r.feedback().contains("still here"));
    assert!(r.feedback().contains("file note"));
    for (t, line) in r.threads[2..].iter().zip(["two", "one"]) {
        assert_eq!(t.status(), "Outdated");
        assert_eq!(r.original_line(t), Some(line));
        assert!(!r.feedback().contains(&t.body));
    }
    let gone = publish(&db, "job", &[])?;
    let r = Review::open(&db, "job", gone)?;
    assert_eq!(r.threads.len(), 4);
    assert!(r.threads.iter().all(|t| t.outdated));
    assert!(r.feedback().is_empty());
    let returned = publish(&db, "job", &[original])?;
    let r = Review::open(&db, "job", returned)?;
    assert!(r.feedback().is_empty());
    assert!(r.highlights.is_empty());
    let unrelated = publish(&db, "other job", &[])?;
    assert!(
        Review::open(&db, "other job", unrelated)?
            .threads
            .is_empty()
    );
    Ok(())
}

#[test]
fn base_side_stays_on_base_and_deleted_duplicates_do_not_jump() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("reviews.sqlite");
    let original = change("api", "code", "first\nretry\nend\nsecond\nretry\ndone\n");
    let first = publish(&db, "task", &[original])?;
    let mut r = Review::open(&db, "task", first)?;
    r.doc.left = true;
    r.comment(false, "base note")?;
    r.doc.left = false;
    comment(&mut r, 2, "removed retry")?;
    comment(&mut r, 5, "surviving retry")?;
    let mut edited = change("api", "code", "first\nend\nsecond\nretry\ndone\n");
    edited.old = Content::new(b"prefix\nbase\n".to_vec());
    let second = publish(&db, "task", &[edited])?;
    let r = Review::open(&db, "task", second)?;
    assert!(r.highlights.contains_key(&("old", 2)));
    assert!(r.highlights.contains_key(&("new", 4)));
    assert!(r.threads[1].outdated);
    assert!(!r.feedback().contains("removed retry"));
    assert!(r.feedback().contains("surviving retry"));
    Ok(())
}
