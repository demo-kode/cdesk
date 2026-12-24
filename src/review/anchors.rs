use crate::capture::Change;
use anyhow::Result;
use imara_diff::{Algorithm, diff, intern::InternedInput};
use rusqlite::{OptionalExtension, Transaction, params};
use std::{collections::HashMap, ops::Range};

// Keep the original comment intact. A missing location in the next snapshot
// means the thread is outdated. Never reattach it just because text reappears.
pub(super) fn carry(
    tx: &Transaction<'_>,
    previous: i64,
    sid: i64,
    files: &[Change],
    keys: &[Vec<u8>],
) -> Result<()> {
    let mut query = tx.prepare(
        "SELECT id,idx,side,line FROM comments WHERE sid=?1 AND closed=0
         UNION ALL
         SELECT c.id,l.idx,c.side,l.line FROM comment_locations l
         JOIN comments c ON c.id=l.comment WHERE l.sid=?1 AND c.closed=0",
    )?;
    let mut groups = HashMap::<(usize, String), Vec<(i64, u32)>>::new();
    let mut rows = query.query([previous])?;
    while let Some(row) = rows.next()? {
        groups
            .entry((row.get(1)?, row.get(2)?))
            .or_default()
            .push((row.get(0)?, row.get(3)?));
    }
    if groups.is_empty() {
        return Ok(());
    }

    let paths: HashMap<_, _> = files
        .iter()
        .enumerate()
        .map(|(i, f)| ((f.repo.as_str(), f.path.as_str()), i))
        .collect();
    let mut source =
        tx.prepare("SELECT repo,path,prev,status,hash FROM files WHERE sid=?1 AND idx=?2")?;
    let mut body =
        tx.prepare("SELECT CASE WHEN ?2='old' THEN old ELSE new END FROM contents WHERE hash=?1")?;
    let mut insert =
        tx.prepare("INSERT INTO comment_locations(sid,comment,idx,line) VALUES(?,?,?,?)")?;
    for ((idx, side), comments) in groups {
        let (repo, path, prev, status, hash): (String, String, String, String, Vec<u8>) = source
            .query_row(params![previous, idx], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?;
        let dest = paths
            .get(&(repo.as_str(), path.as_str()))
            .copied()
            .or_else(|| {
                // Git reports renames relative to the task base, which can be
                // earlier than the preceding review. Cross-repo moves use repo/path.
                let from = if status == "R" { &prev } else { &path };
                let qualified = format!("{repo}/{from}");
                let mut matches = files.iter().enumerate().filter(|(_, f)| {
                    f.status == "R"
                        && ((f.repo == repo && f.old_path == *from)
                            || (f.repo != repo && f.old_path == qualified))
                });
                let (i, _) = matches.next()?;
                matches.next().is_none().then_some(i)
            });
        let Some(dest) = dest else { continue };
        let file = &files[dest];
        if file.status == "D" && status != "D" {
            continue;
        }
        // Only load and compare changed, annotated sides. Whole-file notes
        // need no line matching, even after an edit.
        let mut mapping = None;
        if side != "file" && hash != keys[dest] {
            let before: String = body.query_row(params![hash, side], |row| row.get(0))?;
            let after = if side == "old" { &file.old } else { &file.new };
            if before != after.text.as_ref() {
                mapping = Some(map_lines(&before, &after.text));
            }
        }
        for (id, line) in comments {
            let current = match &mapping {
                Some(map) => match map.get(line as usize) {
                    Some(&n) if n != 0 => n,
                    _ => continue,
                },
                None => line,
            };
            insert.execute(params![sid, id, dest, current])?;
        }
    }
    Ok(())
}

// A composer pins its visible snapshot. If a fix published during typing,
// that publication could not yet carry this comment. Replay just its anchor.
pub(super) fn catch_up(
    tx: &Transaction,
    uid: &str,
    id: i64,
    mut sid: i64,
    mut idx: usize,
    side: &str,
    mut line: u32,
) -> Result<()> {
    let mut snapshots =
        tx.prepare_cached("SELECT id FROM revs WHERE task=? AND id>? ORDER BY id")?;
    for next in snapshots.query_map(params![uid, sid], |row| row.get::<_, i64>(0))? {
        let next = next?;
        let target=tx.query_row(
            "SELECT b.idx,a.hash,b.hash FROM files a JOIN files b ON a.repo=b.repo AND a.path=b.path
             WHERE a.sid=? AND a.idx=? AND b.sid=? AND (a.status='D' OR b.status!='D')",
            params![sid,idx,next],|r| Ok((r.get::<_,usize>(0)?,r.get::<_,Vec<u8>>(1)?,r.get::<_,Vec<u8>>(2)?))
        ).optional()?;
        let Some((dest, before, after)) = target else {
            break;
        };
        if line != 0 && before != after {
            let text = |hash| {
                tx.query_row(
                    "SELECT CASE WHEN ?2='old' THEN old ELSE new END FROM contents WHERE hash=?1",
                    params![hash, side],
                    |row| row.get::<_, String>(0),
                )
            };
            line = map_lines(&text(before)?, &text(after)?)
                .get(line as usize)
                .copied()
                .unwrap_or(0);
            if line == 0 {
                break;
            }
        }
        tx.execute(
            "INSERT INTO comment_locations(sid,comment,idx,line) VALUES(?,?,?,?)",
            params![next, id, dest, line],
        )?;
        sid = next;
        idx = dest;
    }
    Ok(())
}

// One-based line numbers, with zero reserved for an unmatched line. Compare
// consecutive snapshots of the same side, ignoring only line terminators.
fn map_lines(before: &str, after: &str) -> Vec<u32> {
    let input = InternedInput::new(before, after);
    let (old, new) = (&input.before, &input.after);
    let mut map = vec![0; old.len() + 1];
    if old.is_empty() || new.is_empty() {
        return map;
    }
    let (mut a, mut b) = (0, 0);
    let mut hunk = |x: Range<u32>, y: Range<u32>| {
        for (i, j) in (a..x.start).zip(b..y.start) {
            map[i as usize + 1] = j + 1;
        }
        a = x.end;
        b = y.end;
    };
    diff(Algorithm::Histogram, &input, &mut hunk);
    hunk(
        old.len() as u32..old.len() as u32,
        new.len() as u32..new.len() as u32,
    );

    // A moved block may look like a deletion and insertion. Unique lines
    // can be matched directly. Repeated lines need an aligned diff and
    // matching context when the number of occurrences changed.
    let mut counts = vec![(0_u32, 0_u32, 0_u32); input.interner.num_tokens() as usize];
    for token in old {
        counts[token.0 as usize].0 += 1;
    }
    for (i, token) in new.iter().enumerate() {
        let count = &mut counts[token.0 as usize];
        count.1 += 1;
        count.2 = i as u32 + 1;
    }
    for (i, token) in old.iter().enumerate() {
        let (was, now, pos) = counts[token.0 as usize];
        let slot = &mut map[i + 1];
        if was == 1 && now == 1 && !input.interner[*token].trim().is_empty() {
            *slot = pos;
        } else if *slot != 0 && was != now {
            let j = *slot as usize - 1;
            if old.get(i.wrapping_sub(1)) != new.get(j.wrapping_sub(1))
                || old.get(i + 1) != new.get(j + 1)
            {
                *slot = 0;
            }
        }
    }
    map
}
