//! Task-scoped PrePR submission. The UI owns drafts and exact approvals.
mod draft;
mod git;
use crate::{
    data::{Model, Settings, Task, Workspace},
    input::{InputMode, TextInput},
    review::Review,
    secrets,
};
use anyhow::{Context, Result, ensure};
use crossterm::event::KeyEvent;
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Action {
    Commit,
    Push,
    Pr,
    Draft,
}
pub(crate) const ACTIONS: [Action; 4] = [Action::Commit, Action::Push, Action::Pr, Action::Draft];
impl Action {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Commit => "Commit locally",
            Self::Push => "Commit and push",
            Self::Pr => "Commit, push and open PR",
            Self::Draft => "Commit, push and open draft PR",
        }
    }
    fn push(self) -> bool {
        self != Self::Commit
    }
    fn pr(self) -> bool {
        matches!(self, Self::Pr | Self::Draft)
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage {
    Choose,
    Consent,
    Edit,
    Checking,
    Confirm,
    Running,
    Result,
}

pub(crate) struct Entry {
    pub repo: String,
    pub count: usize,
    pub unviewed: usize,
    pub selected: bool,
    pub input: TextInput,
    local: String,
    edited: bool,
}

#[derive(Clone)]
struct Message {
    repo: String,
    title: String,
    body: String,
}
#[derive(Clone)]
struct Job {
    dir: PathBuf,
    db: PathBuf,
    uid: String,
    sid: i64,
    action: Action,
    #[cfg(any(test, feature = "fixtures"))]
    fixture: bool,
    messages: Vec<Message>,
}
enum Event {
    Draft(Result<BTreeMap<String, String>>),
    Preview(Result<Vec<git::Target>>),
    Done(Result<Vec<String>>),
}

pub struct Submission {
    pub stage: Stage,
    pub(crate) entries: Vec<Entry>,
    pub(crate) task: String,
    pub(crate) pos: usize,
    pub(crate) open: usize,
    pub(crate) scroll: usize,
    pub(crate) scroll_max: Cell<usize>,
    pub(crate) detail: String,
    pub(crate) notice: String,
    pub(crate) model_name: String,
    pub(crate) action: Action,
    pub(crate) success: bool,
    job: Job,
    pub(crate) model: Model,
    draft_allowed: bool,
    moves: Vec<(String, String)>,
    approved: Vec<git::Target>,
    rx: Option<Receiver<Event>>,
    cancel: Arc<AtomicBool>,
}
impl Drop for Submission {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl Submission {
    pub fn report(&self) -> &str {
        &self.detail
    }
    pub fn status(&self) -> &str {
        &self.notice
    }
    pub(crate) fn new(ws: &Workspace, task: &Task, r: &Review, cfg: &Settings) -> Result<Self> {
        ensure!(
            task.uid == r.uid && task.snapshot == Some(r.sid),
            "Refresh PrePR first"
        );
        ensure!(!r.files.is_empty(), "No changes to submit");
        ensure!(!task.finished(), "Reopen the task first");
        let title = draft::subject(&task.title);
        let mut counts = BTreeMap::<String, (usize, usize)>::new();
        let mut moves = vec![];
        for f in &r.files {
            let c = counts.entry(f.repo.clone()).or_default();
            c.0 += 1;
            c.1 += usize::from(!f.viewed);
            if f.status == "R"
                && let Some((src, _)) = f.prev.split_once('/')
                && src != f.repo
                && ws
                    .task_dir(&task.uid)
                    .join("work")
                    .join(src)
                    .join(".git")
                    .is_file()
            {
                counts.entry(src.to_owned()).or_default().0 += 1;
                moves.push((src.to_owned(), f.repo.clone()));
            }
        }
        let entries = counts
            .into_iter()
            .map(|(repo, (count, unviewed))| {
                let local = draft::local(&title, &repo, r, ws.is_fixture());
                Entry {
                    repo,
                    count,
                    unviewed,
                    selected: true,
                    input: TextInput::new(InputMode::Area, &local),
                    local,
                    edited: false,
                }
            })
            .collect();
        let route = task.effective_override(cfg).unwrap_or(&cfg.routes[3]);
        let p = cfg
            .providers
            .get(route.provider)
            .context("Check your review connection")?;
        let model = p.resolve(route);
        let model_name = format!("{}  {}", p.name, model.label());
        let job = Job {
            dir: ws.task_dir(&task.uid),
            db: ws.db(),
            uid: task.uid.clone(),
            sid: r.sid,
            #[cfg(any(test, feature = "fixtures"))]
            fixture: ws.is_fixture(),
            action: Action::Commit,
            messages: vec![],
        };
        Ok(Self {
            stage: Stage::Choose,
            entries,
            task: title,
            pos: 0,
            open: r.threads.iter().filter(|t| !t.closed).count(),
            scroll: 0,
            scroll_max: Cell::new(0),
            detail: String::new(),
            notice: String::new(),
            model_name,
            action: Action::Commit,
            success: false,
            job,
            model,
            // A saved Review model or override authorizes this draft. Check the
            // original route, since resolve() also names implicit CLI defaults.
            draft_allowed: !route.name.trim().is_empty()
                || task.approved.contains(&secrets::key_id(p)),
            moves,
            approved: vec![],
            rx: None,
            cancel: Arc::default(),
        })
    }
    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
    pub fn editing(&self) -> bool {
        self.stage == Stage::Edit
    }
    pub fn input(&mut self) -> Option<&mut TextInput> {
        self.editing().then(|| &mut self.entries[self.pos].input)
    }
    pub(crate) fn unviewed(&self) -> usize {
        self.entries
            .iter()
            .filter(|e| e.selected)
            .map(|e| e.unviewed)
            .sum()
    }
    fn worker(&mut self, f: impl FnOnce() -> Event + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(f());
        });
    }
    fn stop_draft(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::default();
        self.rx = None;
    }
    fn start_edit(&mut self, cfg: &Settings, ws: &Workspace, generate: bool) {
        self.stage = Stage::Edit;
        self.notice = "Local draft".into();
        for entry in &mut self.entries {
            // Paste and drag-in text enter through the shared editor, outside key().
            entry.edited |= entry.input.text != entry.local;
        }
        #[cfg(any(test, feature = "fixtures"))]
        if self.job.fixture {
            self.notice = "Offline test draft".into();
            return;
        }
        if !generate || self.entries.iter().filter(|e| e.selected).all(|e| e.edited) {
            return;
        }
        let mut job = self.job.clone();
        job.messages = self
            .entries
            .iter()
            .filter(|e| e.selected && !e.edited)
            .map(|e| Message {
                repo: e.repo.clone(),
                title: String::new(),
                body: String::new(),
            })
            .collect();
        let (cfg, task, home, model, cancel) = (
            cfg.clone(),
            self.task.clone(),
            ws.home.clone(),
            self.model.clone(),
            self.cancel.clone(),
        );
        self.notice = format!("Drafting with {}", self.model_name);
        self.worker(move || {
            Event::Draft(draft::generate(&job, &task, &home, &cfg, &model, &cancel))
        });
    }
    fn check(&mut self) -> Result<()> {
        let mut messages = Vec::new();
        for entry in self.entries.iter().filter(|e| e.selected) {
            let text = entry.input.text.trim();
            let (title, body) = text.split_once('\n').unwrap_or((text, ""));
            let (title, body) = (title.trim(), body.trim());
            ensure!(
                !title.is_empty() && !body.is_empty(),
                "{} needs a title and description",
                entry.repo
            );
            ensure!(
                title.len() <= 512 && body.len() <= 16000,
                "Shorten the description for {}",
                entry.repo
            );
            messages.push(Message {
                repo: entry.repo.clone(),
                title: title.to_owned(),
                body: body.to_owned(),
            });
        }
        self.stop_draft();
        self.job.messages = messages;
        self.notice.clear();
        self.stage = Stage::Checking;
        let job = self.job.clone();
        self.worker(move || Event::Preview(git::prepare(&job)));
        Ok(())
    }
    pub(crate) fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        let event = match rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => {
                self.notice = "Submission worker stopped. Check Git before retrying.".into();
                self.stage = Stage::Edit;
                self.rx = None;
                return true;
            }
            Ok(e) => e,
        };
        self.rx = None;
        match event {
            Event::Draft(Ok(mut drafts)) => {
                let mut applied = 0;
                for e in &mut self.entries {
                    if !e.edited
                        && !e.input.pasting()
                        && e.input.dictation.is_none()
                        && e.input.text == e.local
                        && e.input.selection().is_none()
                        && let Some(text) = drafts.remove(&e.repo)
                    {
                        e.input = TextInput::new(InputMode::Area, &text);
                        e.local = text;
                        applied += 1;
                    }
                }
                self.notice = if applied > 0 {
                    format!("Drafted by {}", self.model_name)
                } else {
                    "Kept your edits".into()
                };
            }
            Event::Draft(Err(_)) => {
                self.notice = "Review model unavailable. Using local draft.".into()
            }
            Event::Preview(Ok(targets)) => {
                self.approved = targets;
                self.stage = Stage::Confirm;
                self.scroll = 0;
                self.detail = format!(
                    "{}   {} open threads   {} unviewed\n",
                    self.action.label(),
                    self.open,
                    self.unviewed()
                );
                #[cfg(any(test, feature = "fixtures"))]
                if self.job.fixture {
                    self.detail.push_str("Test only. Nothing will be sent.\n")
                }
                for (t, msg) in self.approved.iter().zip(&self.job.messages) {
                    self.detail += &format!(
                        "\n{}   {}   {}\n",
                        msg.repo,
                        t.repo.branch,
                        &t.head[..10.min(t.head.len())]
                    );
                    self.detail += &match t.count {
                        0 => "Commit reviewed changes.\n".to_owned(),
                        1 => "Combine the task commit and reviewed changes into one.\n".to_owned(),
                        n => format!("Squash {n} commits and reviewed changes into one.\n"),
                    };
                    if self.action.push() {
                        self.detail += &format!("Push to {}\n", t.remote)
                    }
                    if self.action.pr() {
                        self.detail += "PR target is the GitHub default branch.\n"
                    }
                    self.detail += &format!("\n{}\n{}\n", msg.title, msg.body);
                }
            }
            Event::Preview(Err(e)) => {
                self.stage = Stage::Edit;
                self.notice = format!("{e:#}");
            }
            Event::Done(result) => {
                self.stage = Stage::Result;
                self.scroll = 0;
                self.success = result.is_ok();
                self.detail = match result {
                    Ok(log) => log.join("\n"),
                    Err(e) => format!("{e:#}"),
                };
            }
        }
        true
    }
    fn next(&mut self, back: bool) {
        let n = self.entries.len();
        for _ in 0..n {
            self.pos = (self.pos + if back { n - 1 } else { 1 }) % n;
            if self.entries[self.pos].selected {
                break;
            }
        }
    }
    fn choose(&mut self, action: Action, cfg: &Settings, ws: &Workspace) -> Result<()> {
        let selected = self
            .entries
            .iter()
            .filter(|e| e.selected)
            .map(|e| e.repo.as_str())
            .collect::<BTreeSet<_>>();
        ensure!(!selected.is_empty(), "Select a repository with Space");
        for (a, b) in &self.moves {
            ensure!(
                selected.contains(a.as_str()) == selected.contains(b.as_str()),
                "Select both sides of the move between {a} and {b}"
            );
        }
        self.action = action;
        self.job.action = action;
        if !self.entries[self.pos].selected {
            self.next(false)
        }
        if self.draft_allowed || ws.is_fixture() {
            self.start_edit(cfg, ws, true)
        } else {
            self.stage = Stage::Consent;
        }
        Ok(())
    }
    // Returns true only when the overlay should close.
    pub(crate) fn key(
        &mut self,
        name: &str,
        key: KeyEvent,
        ws: &Workspace,
        cfg: &Settings,
    ) -> Result<bool> {
        if matches!(self.stage, Stage::Edit) && self.entries[self.pos].input.pasting() {
            return Ok(false);
        }
        if matches!(name, "Esc" | "Ctrl+c") {
            match self.stage {
                Stage::Choose | Stage::Result => return Ok(true),
                Stage::Consent | Stage::Edit => {
                    self.stop_draft();
                    self.stage = Stage::Choose;
                    self.notice.clear()
                }
                Stage::Confirm | Stage::Checking => {
                    self.rx = None;
                    self.stage = Stage::Edit;
                    self.notice.clear()
                }
                Stage::Running => {}
            }
            return Ok(false);
        }
        if matches!(self.stage, Stage::Result | Stage::Confirm) {
            match name {
                "Up" | "PageUp" => {
                    self.scroll = self.scroll.saturating_sub(if name == "Up" { 1 } else { 6 })
                }
                "Down" | "PageDown" => {
                    self.scroll = (self.scroll + if name == "Down" { 1 } else { 6 })
                        .min(self.scroll_max.get())
                }
                "Home" => self.scroll = 0,
                "End" => self.scroll = self.scroll_max.get(),
                _ => {}
            }
        }
        match self.stage {
            Stage::Choose => match name {
                "Up" => self.pos = self.pos.saturating_sub(1),
                "Down" => self.pos = (self.pos + 1).min(self.entries.len() - 1),
                " " => self.entries[self.pos].selected ^= true,
                _ => {
                    if let Some(n) = ["a", "b", "c", "d"]
                        .iter()
                        .position(|s| name.eq_ignore_ascii_case(s))
                    {
                        self.choose(ACTIONS[n], cfg, ws)?;
                    }
                }
            },
            Stage::Consent => match name {
                "y" | "Y" => {
                    self.draft_allowed = true;
                    self.start_edit(cfg, ws, true)
                }
                "n" | "N" => self.start_edit(cfg, ws, false),
                _ => {}
            },
            Stage::Edit => match name {
                "Tab" | "PageDown" => self.next(false),
                "Shift+Tab" | "PageUp" => self.next(true),
                "Alt+Enter" | "Ctrl+Alt+Enter" => self.check()?,
                _ => {
                    let entry = &mut self.entries[self.pos];
                    entry.input.edit(key);
                    entry.edited |= entry.input.text != entry.local;
                }
            },
            Stage::Confirm => match name {
                "y" | "Y" => {
                    let (job, approved) = (self.job.clone(), self.approved.clone());
                    self.stage = Stage::Running;
                    self.worker(move || Event::Done(git::execute(&job, &approved)));
                }
                "n" | "N" => self.stage = Stage::Edit,
                _ => {}
            },
            Stage::Result if !self.success && name == "Enter" => self.stage = Stage::Edit,
            _ => {}
        }
        Ok(false)
    }
}
