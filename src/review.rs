use crate::capture::Change;
use anyhow::{Context, Result, ensure};
use imara_diff::{Algorithm, diff, intern::InternedInput, sources::lines_with_terminator};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::{
    cell::OnceCell,
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
};
mod anchors;
mod discussion;
#[cfg(any(test, feature = "fixtures"))]
pub(crate) use discussion::sample_latest;
pub(crate) use discussion::{Batch, Outcome, PREFIX, Queue};

pub(crate) fn db(path: &Path) -> Result<Connection> {
    let c = Connection::open(path)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    c.execute_batch("PRAGMA journal_mode=WAL;PRAGMA synchronous=NORMAL;PRAGMA foreign_keys=ON;
    CREATE TABLE IF NOT EXISTS revs(id INTEGER PRIMARY KEY,task TEXT NOT NULL,hash BLOB NOT NULL);
    CREATE INDEX IF NOT EXISTS by_task ON revs(task,id);
    CREATE TABLE IF NOT EXISTS contents(hash BLOB PRIMARY KEY,old TEXT,new TEXT,note TEXT) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS files(sid INTEGER REFERENCES revs(id),idx INTEGER,repo TEXT,path TEXT,prev TEXT,status TEXT,hash BLOB REFERENCES contents(hash),seen INTEGER,PRIMARY KEY(sid,idx)) WITHOUT ROWID;
    CREATE TABLE IF NOT EXISTS comments(id INTEGER PRIMARY KEY,sid INTEGER,idx INTEGER,side TEXT,line INTEGER,body TEXT,closed INTEGER,FOREIGN KEY (sid,idx) REFERENCES files(sid,idx));
    CREATE INDEX IF NOT EXISTS by_rev ON comments(sid,idx);
    CREATE TABLE IF NOT EXISTS replies(
        id INTEGER PRIMARY KEY, comment INTEGER NOT NULL REFERENCES comments(id),
        agent INTEGER NOT NULL, body TEXT NOT NULL
    );
    CREATE INDEX IF NOT EXISTS by_comment ON replies(comment,id);
    CREATE TABLE IF NOT EXISTS comment_locations(
        sid INTEGER NOT NULL, comment INTEGER NOT NULL REFERENCES comments(id),
        idx INTEGER NOT NULL, line INTEGER NOT NULL, PRIMARY KEY(sid,comment),
        FOREIGN KEY(sid,idx) REFERENCES files(sid,idx)
    ) WITHOUT ROWID;")?;
    Ok(c)
}
pub fn publish(path: &Path, uid: &str, files: &[Change]) -> Result<i64> {
    let mut conn = db(path)?;
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let sid = store_snapshot(&tx, uid, files)?;
    tx.commit()?;
    Ok(sid)
}
fn store_snapshot(tx: &rusqlite::Transaction, uid: &str, files: &[Change]) -> Result<i64> {
    let keys = files.iter().map(Change::key).collect::<Vec<_>>();
    let mut digest = Sha256::new();
    for key in &keys {
        digest.update(key)
    }
    let fingerprint = digest.finalize().to_vec();
    let last: Option<(i64, Vec<u8>)> = tx
        .query_row(
            "SELECT id,hash FROM revs WHERE task=? ORDER BY id DESC LIMIT 1",
            [uid],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let mut viewed = std::collections::HashSet::new();
    if let Some((sid, ref hash)) = last {
        if *hash == fingerprint {
            return Ok(sid);
        }
        let mut q = tx.prepare("SELECT hash FROM files WHERE sid=? AND seen=1")?;
        for hash in q.query_map([sid], |r| r.get::<_, Vec<u8>>(0))? {
            viewed.insert(hash?);
        }
    }
    tx.execute(
        "INSERT INTO revs(task,hash) VALUES(?,?)",
        params![uid, fingerprint],
    )?;
    let sid = tx.last_insert_rowid();
    {
        let mut insert = tx.prepare("INSERT OR IGNORE INTO contents VALUES(?,?,?,?)")?;
        let mut entry = tx.prepare("INSERT INTO files VALUES(?,?,?,?,?,?,?,?)")?;
        for (i, (f, key)) in files.iter().zip(&keys).enumerate() {
            insert.execute(params![key, &*f.old.text, &*f.new.text, f.note()])?;
            entry.execute(params![
                sid,
                i,
                f.repo,
                f.path,
                f.old_path,
                f.status,
                key,
                viewed.contains(key)
            ])?;
        }
    }
    if let Some((previous, _)) = last {
        anchors::carry(tx, previous, sid, files, &keys)?;
    }
    Ok(sid)
}
#[derive(Clone, Debug)]
pub struct FileMeta {
    pub repo: String,
    pub path: String,
    pub prev: String,
    pub status: String,
    pub viewed: bool,
    pub test: bool,
    pub comments: usize,
}
pub fn is_test(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let mut pieces = path.rsplit('/');
    let name = pieces.next().unwrap_or_default();
    if pieces.any(|s| {
        matches!(
            s,
            "test"
                | "tests"
                | "__tests__"
                | "testing"
                | "spec"
                | "specs"
                | "e2e"
                | "integrationtest"
                | "androidtest"
        ) || s.ends_with(".tests")
    }) {
        return true;
    }
    let stem = name.rsplit_once('.').map_or(name, |p| p.0);
    stem.split(['.', '_', '-'])
        .any(|s| matches!(s, "test" | "tests" | "spec" | "specs" | "e2e" | "conftest"))
        || stem.ends_with("tests")
        || stem.ends_with("testcase")
        || stem.ends_with("spec")
}
#[derive(Clone, Debug)]
pub struct Reply {
    pub id: i64,
    pub agent: bool,
    pub body: String,
}
#[derive(Clone, Debug)]
pub struct Thread {
    pub id: i64,
    pub sid: i64,
    pub idx: usize,
    pub repo: String,
    pub path: String,
    pub side: String,
    pub line: u32,
    pub body: String,
    pub replies: Vec<Reply>,
    pub closed: bool,
    pub outdated: bool,
    original: OnceCell<Option<String>>,
}
impl Thread {
    pub fn last_id(&self) -> i64 {
        self.replies.last().map_or(0, |m| m.id)
    }
    pub fn answered(&self) -> bool {
        self.replies.last().is_some_and(|m| m.agent)
    }
    fn pending(&self) -> bool {
        !self.closed && !self.outdated && !self.answered()
    }
    pub fn status(&self) -> &'static str {
        if self.closed {
            "Done"
        } else if self.outdated {
            "Outdated"
        } else if self.answered() {
            "Your turn"
        } else {
            "Unsent"
        }
    }
    pub fn location(&self) -> String {
        let where_ = if self.side == "file" {
            "whole file".into()
        } else {
            format!("{} {}", self.side, self.line)
        };
        format!("{}/{}  {where_}", self.repo, self.path)
    }
    pub fn label(&self) -> String {
        let mut s = String::new();
        self.append_to(&mut s, |_, _| {});
        s
    }
    fn append_to(&self, s: &mut String, mut offset: impl FnMut(i64, usize)) {
        s.push_str(&format!(
            "Thread #{}   {}\nYou    ",
            self.id,
            self.location()
        ));
        offset(0, s.len());
        s.push_str(&self.body);
        let mut agent = false;
        for reply in &self.replies {
            s.push('\n');
            if agent != reply.agent {
                agent = reply.agent;
                s.push_str(if agent { "PrePR  " } else { "You    " });
            }
            if !agent {
                offset(reply.id, s.len());
            }
            s.push_str(&reply.body);
        }
    }
}
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Slot {
    pub old: u32,
    pub new: u32,
    pub changed: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Code(usize, Slot),
    Gap(usize, usize),
}
#[derive(Default, Debug)]
pub struct Source {
    pub text: String,
    ends: Vec<usize>,
}
impl Source {
    fn new(text: String) -> Self {
        let mut ends = vec![0];
        ends.extend(text.match_indices('\n').map(|(n, _)| n + 1));
        if *ends.last().unwrap() != text.len() {
            ends.push(text.len())
        }
        Self { text, ends }
    }
    pub fn line(&self, n: u32) -> &str {
        let i = n as usize;
        if i == 0 || i >= self.ends.len() {
            return "";
        }
        self.text[self.ends[i - 1]..self.ends[i]].trim_end_matches(['\n', '\r'])
    }
    fn len(&self) -> u32 {
        self.ends.len() as u32 - 1
    }
}
#[derive(Default, Debug)]
pub struct Doc {
    pub old: Source,
    pub new: Source,
    pub note: String,
    pub slots: Vec<Slot>,
    expanded: Vec<bool>,
    pub rows: Vec<Row>,
    pub pos: usize,
    pub added: u32,
    pub removed: u32,
    pub left: bool,
    pub raw_old: bool,
}
impl Doc {
    pub fn new(before: String, after: String, note: String, mode: u8, deleted: bool) -> Self {
        let mut d = Self {
            old: Source::new(before),
            new: Source::new(after),
            note,
            raw_old: deleted,
            ..Default::default()
        };
        if d.note.is_empty() {
            let mut changes = vec![];
            let mut both = |old: Range<u32>, new: Range<u32>| changes.push((old, new));
            if d.old.text != d.new.text {
                if d.old.len() == 0 || d.new.len() == 0 {
                    both(0..d.old.len(), 0..d.new.len())
                } else {
                    let input = InternedInput::new(
                        lines_with_terminator(&d.old.text),
                        lines_with_terminator(&d.new.text),
                    );
                    diff(Algorithm::Histogram, &input, &mut both)
                }
            }
            let (mut a, mut b) = (0, 0);
            let end = (d.old.len()..d.old.len(), d.new.len()..d.new.len());
            for (x, y) in changes.into_iter().chain([end]) {
                while a < x.start && b < y.start {
                    a += 1;
                    b += 1;
                    d.slots.push(Slot {
                        old: a,
                        new: b,
                        changed: false,
                    });
                }
                d.removed += x.end - x.start;
                d.added += y.end - y.start;
                for i in 0..(x.end - x.start).max(y.end - y.start) {
                    d.slots.push(Slot {
                        old: if x.start + i < x.end {
                            x.start + i + 1
                        } else {
                            0
                        },
                        new: if y.start + i < y.end {
                            y.start + i + 1
                        } else {
                            0
                        },
                        changed: true,
                    });
                }
                a = x.end;
                b = y.end;
            }
            d.expanded = vec![false; d.slots.len()];
            let mut found = false;
            for (i, slot) in d.slots.iter().enumerate() {
                if slot.changed {
                    let end = (i + 5).min(d.slots.len());
                    d.expanded[i.saturating_sub(4)..end].fill(true);
                    found = true
                }
            }
            if !found {
                let n = 20.min(d.slots.len());
                d.expanded[..n].fill(true)
            }
        }
        d.rebuild(mode, None);
        d
    }
    pub fn anchor(&self) -> (&'static str, u32) {
        if let Some(Row::Code(_, s)) = self.rows.get(self.pos) {
            if s.new == 0 || self.left && s.old > 0 {
                return ("old", s.old);
            }
            return ("new", s.new);
        }
        ("file", 0)
    }
    pub fn reveal(&mut self, mode: u8, i: usize) {
        let n = (i + 21).min(self.slots.len());
        self.expanded[i.saturating_sub(20)..n].fill(true);
        self.rebuild(mode, Some(i));
    }
    pub fn change_mode(&mut self, mode: u8) {
        let offset = match self.rows.get(self.pos) {
            Some(Row::Code(i, _)) => Some(*i),
            Some(Row::Gap(i, _)) => Some(*i),
            _ => None,
        };
        self.left = self.anchor().0 == "old";
        if let Some(i) = offset
            && !self.expanded[i]
        {
            let end = (i + 21).min(self.slots.len());
            self.expanded[i.saturating_sub(20)..end].fill(true)
        }
        self.rebuild(mode, offset);
    }
    fn rebuild(&mut self, mode: u8, target: Option<usize>) {
        self.rows.clear();
        let mut i = 0;
        while i < self.slots.len() {
            let start = i;
            if mode == 2 {
                let mut s = self.slots[i];
                if self.raw_old {
                    s.new = 0
                } else {
                    s.old = 0
                }
                if s.old + s.new > 0 {
                    self.rows.push(Row::Code(i, s))
                }
                i += 1
            } else if !self.expanded[i] {
                while i < self.slots.len() && !self.expanded[i] {
                    i += 1
                }
                self.rows.push(Row::Gap(start, i))
            } else if mode == 1 && self.slots[i].changed {
                while i < self.slots.len() && self.slots[i].changed {
                    i += 1
                }
                for left in [true, false] {
                    for j in start..i {
                        let mut s = self.slots[j];
                        if left {
                            s.new = 0
                        } else {
                            s.old = 0
                        }
                        if s.old + s.new > 0 {
                            self.rows.push(Row::Code(j, s))
                        }
                    }
                }
            } else {
                self.rows.push(Row::Code(i, self.slots[i]));
                i += 1
            }
        }
        self.pos = if let Some(slot) = target {
            self.rows
                .iter()
                .enumerate()
                .filter_map(|(j, r)| {
                    if let Row::Code(i, s) = r {
                        Some((
                            (
                                i.abs_diff(slot),
                                if self.left { s.old == 0 } else { s.new == 0 },
                            ),
                            j,
                        ))
                    } else {
                        None
                    }
                })
                .min()
                .map_or(0, |r| r.1)
        } else {
            self.rows
                .iter()
                .position(|r| matches!(r,Row::Code(_,s) if s.changed && s.new>0))
                .or_else(|| {
                    self.rows
                        .iter()
                        .position(|r| matches!(r,Row::Code(_,s) if s.changed))
                })
                .unwrap_or(0)
        };
    }
    pub fn step(&mut self, n: isize) {
        self.pos = self
            .pos
            .saturating_add_signed(n)
            .min(self.rows.len().saturating_sub(1));
    }
    pub fn page(&mut self, mode: u8, dir: isize) {
        if mode == 2 {
            self.step(20 * dir);
            return;
        }
        let Some(row) = self.rows.get(self.pos) else {
            return;
        };
        let target = match row {
            Row::Code(i, _) => i.saturating_add_signed(dir * 20),
            Row::Gap(a, b) => {
                if dir > 0 {
                    a + 19
                } else {
                    b.saturating_sub(20)
                }
            }
        };
        let mut j = self.pos as isize;
        while j >= 0 && j < self.rows.len() as isize {
            if let Row::Gap(a, b) = self.rows[j as usize] {
                let range = if dir > 0 {
                    a..(a + 20).min(b)
                } else {
                    b.saturating_sub(20).max(a)..b
                };
                self.expanded[range].fill(true);
                self.rebuild(mode, Some(target));
                return;
            }
            j += dir;
        }
        self.step(20 * dir)
    }
}
pub struct Review {
    pub uid: String,
    pub sid: i64,
    conn: Connection,
    pub files: Vec<FileMeta>,
    pub visible: Vec<usize>,
    pub pos: usize,
    pub hide_tests: bool,
    pub mode: u8,
    pub files_focus: bool,
    pub doc: Doc,
    pub threads: Vec<Thread>,
    pub source: PathBuf,
    pub highlights: HashMap<(&'static str, u32), Vec<usize>>,
}
impl Review {
    pub fn open(path: &Path, uid: &str, sid: i64) -> Result<Self> {
        let conn = db(path)?;
        ensure!(
            conn.query_row("SELECT task FROM revs WHERE id=?", [sid], |r| r
                .get::<_, String>(0))?
                == uid,
            "Wrong task"
        );
        let mut files = vec![];
        {
            let mut stmt = conn
                .prepare("SELECT repo,path,prev,status,seen FROM files WHERE sid=? ORDER BY idx")?;
            let mut rows = stmt.query([sid])?;
            while let Some(r) = rows.next()? {
                let name: String = r.get(1)?;
                files.push(FileMeta {
                    repo: r.get(0)?,
                    test: is_test(&name),
                    path: name,
                    prev: r.get(2)?,
                    status: r.get(3)?,
                    viewed: r.get(4)?,
                    comments: 0,
                });
            }
        }
        let mut view = Self {
            uid: uid.into(),
            sid,
            conn,
            files,
            visible: vec![],
            pos: 0,
            hide_tests: true,
            mode: 0,
            files_focus: true,
            doc: Doc::default(),
            threads: vec![],
            source: path.into(),
            highlights: HashMap::new(),
        };
        view.filter(true)?;
        view.reload_threads()?;
        Ok(view)
    }
    pub fn index(&self) -> Option<usize> {
        self.visible.get(self.pos).copied()
    }
    pub fn file(&self) -> Option<&FileMeta> {
        self.files.get(self.index()?)
    }
    pub fn filter(&mut self, hide: bool) -> Result<()> {
        let old = self.index();
        self.hide_tests = hide;
        self.visible = self
            .files
            .iter()
            .enumerate()
            .filter_map(|(i, f)| (!hide || !f.test).then_some(i))
            .collect();
        self.pos = old
            .and_then(|n| self.visible.iter().position(|&i| i >= n))
            .unwrap_or_default();
        if self.index() != old {
            self.load()?
        }
        Ok(())
    }
    pub fn choose(&mut self, pos: usize) -> Result<()> {
        let next = pos.min(self.visible.len().saturating_sub(1));
        if next != self.pos {
            self.pos = next;
            self.load()?
        }
        Ok(())
    }
    fn load(&mut self) -> Result<()> {
        let Some(i) = self.index() else {
            self.doc = Doc::default();
            return Ok(());
        };
        let mut stmt = self.conn.prepare_cached(
            "SELECT old,new,note FROM files JOIN contents USING(hash) WHERE sid=? AND idx=?",
        )?;
        let (old, new, note) = stmt.query_row(params![self.sid, i], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?;
        drop(stmt);
        self.doc = Doc::new(old, new, note, self.mode, self.files[i].status == "D");
        self.markers();
        Ok(())
    }
    pub fn mode(&mut self, m: u8) {
        self.mode = m;
        self.doc.change_mode(m)
    }
    pub(crate) fn split_pair(&self) -> bool {
        self.mode == 0
            && matches!(self.doc.rows.get(self.doc.pos),
            Some(Row::Code(_,s)) if s.old != 0 && s.new != 0)
    }
    // Move in screen order, skipping the empty half of additions and deletions.
    pub(crate) fn focus_right(&mut self) {
        if self.files_focus {
            if self.file().is_none() {
                return;
            }
            self.files_focus = false;
            self.doc.left = self.mode == 0
                && matches!(self.doc.rows.get(self.doc.pos),
                Some(Row::Code(_,s)) if s.old != 0);
        } else if self.split_pair() {
            self.doc.left = false;
        }
    }
    pub(crate) fn focus_left(&mut self) {
        if !self.files_focus && self.split_pair() && !self.doc.left {
            self.doc.left = true;
        } else {
            self.files_focus = true;
        }
    }
    pub fn jump_to_thread(&mut self, index: usize) -> Result<()> {
        let t = self.threads.get(index).context("No thread")?;
        ensure!(
            !t.outdated,
            "Outdated comment. No matching location in this snapshot."
        );
        ensure!(t.sid == self.sid, "This is an earlier snapshot");
        let (idx, old, line) = (t.idx, t.side == "old", t.line);
        if self.files[idx].test && self.hide_tests {
            self.filter(false)?;
        }
        let pos = self
            .visible
            .iter()
            .position(|&i| i == idx)
            .context("No matching file")?;
        self.choose(pos)?;
        if self.mode == 2 && old && !self.doc.raw_old {
            self.mode(1);
        }
        self.doc.left = old;
        self.files_focus = false;
        if line > 0
            && let Some(i) = self
                .doc
                .slots
                .iter()
                .position(|s| if old { s.old == line } else { s.new == line })
        {
            self.doc.reveal(self.mode, i);
        }
        Ok(())
    }
    pub fn restore_focus(&mut self, previous: &Self) -> Result<()> {
        self.mode(previous.mode);
        self.filter(previous.hide_tests)?;
        // A fix can close the selected thread just before its snapshot arrives.
        if let Some(thread) = previous.at_cursor().or_else(|| {
            let i = previous.highlights.get(&previous.doc.anchor())?.first()?;
            previous.threads.get(*i)
        }) {
            let id = thread.id;
            if let Some(n) = self
                .threads
                .iter()
                .position(|t| t.id == id && t.sid == self.sid)
            {
                self.jump_to_thread(n)?;
                self.files_focus = previous.files_focus;
                return Ok(());
            }
        }
        if let Some(file) = previous.file()
            && let Some(pos) = self
                .visible
                .iter()
                .position(|&i| self.files[i].repo == file.repo && self.files[i].path == file.path)
        {
            self.choose(pos)?;
            self.files_focus = previous.files_focus;
        }
        Ok(())
    }
    pub fn viewed(&mut self) -> Result<()> {
        let i = self.index().context("Select a file")?;
        self.conn.execute(
            "UPDATE files SET seen=1-seen WHERE sid=? AND idx=?",
            params![self.sid, i],
        )?;
        self.files[i].viewed = !self.files[i].viewed;
        Ok(())
    }
    pub fn at_cursor(&self) -> Option<&Thread> {
        let key = self.doc.anchor();
        if key.1 == 0 {
            return None;
        }
        self.highlights
            .get(&key)?
            .iter()
            .map(|&i| &self.threads[i])
            .find(|t| !t.closed)
    }
    fn markers(&mut self) {
        self.highlights.clear();
        if let Some(i) = self.index() {
            for (n, t) in self.threads.iter().enumerate() {
                if self.sid == t.sid && i == t.idx {
                    let side = match t.side.as_str() {
                        "old" => "old",
                        "new" => "new",
                        _ => "file",
                    };
                    self.highlights.entry((side, t.line)).or_default().push(n);
                }
            }
        }
    }
    pub fn reload_threads(&mut self) -> Result<()> {
        self.threads.clear();
        for f in &mut self.files {
            f.comments = 0;
        }
        {
            // A thread owns its replies and resolution once. Only its file and
            // line are projected onto the snapshot being viewed.
            let mut stmt = self.conn.prepare(
                "SELECT c.id, f.sid, f.idx, f.repo, f.path, c.side,
                        COALESCE(l.line,c.line), c.body, c.closed
                 FROM revs r JOIN comments c ON c.sid=r.id
                 LEFT JOIN comment_locations l ON l.sid=?2 AND l.comment=c.id
                 JOIN files f ON f.sid=COALESCE(l.sid,c.sid) AND f.idx=COALESCE(l.idx,c.idx)
                 WHERE r.task=?1 AND c.sid<=?2 ORDER BY c.id DESC",
            )?;
            let mut rows = stmt.query(params![&self.uid, self.sid])?;
            while let Some(r) = rows.next()? {
                let sid = r.get(1)?;
                let closed = r.get(8)?;
                let t = Thread {
                    id: r.get(0)?,
                    sid,
                    idx: r.get(2)?,
                    repo: r.get(3)?,
                    path: r.get(4)?,
                    side: r.get(5)?,
                    line: r.get(6)?,
                    body: r.get(7)?,
                    replies: vec![],
                    closed,
                    outdated: sid != self.sid && !closed,
                    original: OnceCell::new(),
                };
                if t.sid == self.sid && !t.closed {
                    self.files[t.idx].comments += 1
                }
                self.threads.push(t)
            }
            // Load the complete discussion in one pass, including legacy
            // threads whose first message contains earlier reviewer notes.
            let mut stmt = self.conn.prepare(
                "SELECT p.comment,p.id,p.agent,p.body FROM revs r
                 JOIN comments c ON c.sid=r.id JOIN replies p ON p.comment=c.id
                 WHERE r.task=?1 AND c.sid<=?2 ORDER BY p.comment DESC,p.id",
            )?;
            let mut rows = stmt.query(params![&self.uid, self.sid])?;
            let mut threads = self.threads.iter_mut().peekable();
            while let Some(row) = rows.next()? {
                let id: i64 = row.get(0)?;
                while threads.next_if(|t| t.id > id).is_some() {}
                if let Some(t) = threads.peek_mut().filter(|t| t.id == id) {
                    t.replies.push(Reply {
                        id: row.get(1)?,
                        agent: row.get(2)?,
                        body: row.get(3)?,
                    });
                }
            }
        }
        self.markers();
        Ok(())
    }
    pub fn original_line<'a>(&self, t: &'a Thread) -> Option<&'a str> {
        if !t.outdated {
            return None;
        }
        Self::code_line(&self.conn, t)
    }
    fn code_line<'a>(conn: &Connection, t: &'a Thread) -> Option<&'a str> {
        if t.line == 0 {
            return None;
        }
        t.original
            .get_or_init(|| {
                conn.query_row(
                    "SELECT CASE WHEN ?3='old' THEN old ELSE new END
                 FROM files JOIN contents USING(hash) WHERE sid=?1 AND idx=?2",
                    params![t.sid, t.idx, t.side],
                    |row| {
                        Ok(row
                            .get_ref(0)?
                            .as_str()?
                            .lines()
                            .nth(t.line as usize - 1)
                            .map(str::to_owned))
                    },
                )
                .ok()
                .flatten()
            })
            .as_deref()
    }
    pub fn comment(&mut self, whole: bool, text: &str) -> Result<()> {
        self.add_comment(whole, text).map(|_| ())
    }
    pub(crate) fn add_comment(&mut self, whole: bool, text: &str) -> Result<i64> {
        let i = self.index().context("Select a file")?;
        let (side, n) = if whole {
            ("file", 0)
        } else {
            self.doc.anchor()
        };
        ensure!(
            whole || n > 0,
            "Select a line or press C for a file comment"
        );
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO comments(sid,idx,side,line,body,closed) VALUES(?,?,?,?,?,0)",
            params![self.sid, i, side, n, text],
        )?;
        let id = tx.last_insert_rowid();
        anchors::catch_up(&tx, &self.uid, id, self.sid, i, side, n)?;
        tx.commit()?;
        self.reload_threads()?;
        Ok(id)
    }
    pub fn reply(&mut self, n: usize, text: Option<&str>) -> Result<()> {
        let t = self.threads.get(n).context("No thread")?;
        if let Some(body) = text {
            let tx = self.conn.transaction()?;
            tx.execute(
                "INSERT INTO replies(comment,agent,body) VALUES(?,0,?)",
                params![t.id, body],
            )?;
            tx.execute("UPDATE comments SET closed=0 WHERE id=?", [t.id])?;
            tx.commit()?;
        } else {
            self.conn
                .execute("UPDATE comments SET closed=1-closed WHERE id=?", [t.id])?;
        }
        self.reload_threads()
    }
    pub fn feedback(&self) -> String {
        self.threads
            .iter()
            .filter(|t| t.pending())
            .map(Thread::label)
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}
