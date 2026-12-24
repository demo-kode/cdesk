use anyhow::{Context, Result, ensure};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
};
use uuid::Uuid;
pub fn id() -> String {
    Uuid::new_v4().simple().to_string()[..16].to_owned()
}
pub fn private(path: &Path) -> Result<()> {
    if !path.exists() {
        fs::create_dir_all(path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
        }
    }
    ensure!(
        path.is_dir() && !path.is_symlink(),
        "Expected a private directory at {}",
        path.display()
    );
    Ok(())
}
pub fn save<T: Serialize + ?Sized>(p: &Path, v: &T) -> Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(p.parent().context("Invalid file location")?)?;
    serde_json::to_writer(&mut file, v)?;
    file.flush()?;
    file.persist(p)?;
    Ok(())
}
pub fn read<T: serde::de::DeserializeOwned>(p: &Path) -> Result<T> {
    serde_json::from_slice(&fs::read(p)?).with_context(|| format!("Reading {}", p.display()))
}
pub fn home() -> Result<PathBuf> {
    if let Some(p) = env::var_os("CDESK_HOME") {
        return Ok(p.into());
    }
    if let Some(p) = env::var_os(if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_STATE_HOME"
    }) {
        return Ok(PathBuf::from(p).join("cdesk-rust"));
    }
    Ok(
        PathBuf::from(env::var_os("HOME").context("Set CDESK_HOME")?)
            .join(".local/state/cdesk-rust"),
    )
}
pub fn lock(path: &Path) -> Result<File> {
    let f = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?;
    f.try_lock_exclusive()
        .context("This workspace is open in another cdesk process")?;
    Ok(f)
}
#[derive(Clone, Serialize, Deserialize, Default, PartialEq, Debug)]
#[serde(default)]
pub struct Model {
    pub provider: usize,
    pub name: String,
    pub effort: String,
}
impl Model {
    pub fn model_name(&self) -> &str {
        if self.name.is_empty() {
            "Provider decides"
        } else {
            &self.name
        }
    }
    pub fn effort_name(&self) -> &str {
        match self.effort.as_str() {
            "" => "Not specified",
            "none" => "None",
            "minimal" => "Minimal",
            "low" => "Low",
            "medium" => "Medium",
            "high" => "High",
            "xhigh" => "Extra high",
            "max" => "Max",
            level => level,
        }
    }
    pub fn label(&self) -> String {
        if self.effort.is_empty() {
            return self.model_name().into();
        }
        format!("{}  {}", self.model_name(), self.effort_name())
    }
}
#[derive(Clone, Serialize, Deserialize, Default, Debug)]
#[serde(default)]
pub struct Provider {
    pub name: String,
    pub cli: String,
    pub claude: bool,
    pub url: String,
    pub key_env: String,
    pub auto: bool,
    // User preference, independent of catalog order, refreshes and the provider switch.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub harness_excluded: BTreeSet<String>,
    pub models: Vec<String>,
    pub contexts: BTreeMap<String, u64>,
    pub tools: BTreeMap<String, bool>,
    pub limited_until: u64,
    // Account readings are shared by the provider's agents, never saved with credentials.
    #[serde(skip)]
    pub weekly: Option<crate::metrics::WeeklyUsage>,
    pub efforts: BTreeMap<String, Vec<String>>,
    pub preferred_model: String,
    pub preferred_efforts: BTreeMap<String, String>,
}
impl Provider {
    // The checkboxes control every picker. The provider switch separately
    // controls whether the harness may route work here automatically.
    pub fn selected_models(&self) -> impl Iterator<Item = &String> {
        self.models
            .iter()
            .filter(|name| !self.harness_excluded.contains(*name))
    }

    pub fn harness_allows(&self, name: &str) -> bool {
        // With exclusions we need an explicit ID. An unknown CLI default could
        // silently select one of the models the user turned off.
        self.auto
            && (self.harness_excluded.is_empty()
                || (!name.is_empty() && !self.harness_excluded.contains(name)))
    }

    pub fn builtin_codex(&self) -> bool {
        !self.claude && self.url.is_empty() && matches!(self.cli.as_str(), "codex" | "codex.exe")
    }
    pub fn resolve(&self, selected: &Model) -> Model {
        let mut m = selected.clone();
        if m.name.is_empty() {
            m.name.clone_from(&self.preferred_model);
        }
        if m.effort.is_empty()
            && let Some(level) = self.preferred_efforts.get(&m.name)
        {
            m.effort.clone_from(level);
        }
        m
    }
    pub fn reset_catalog(&mut self) {
        self.weekly = None;
        self.models.clear();
        self.efforts.clear();
        self.preferred_efforts.clear();
        self.preferred_model.clear();
        self.contexts.clear();
        self.tools.clear();
    }
}
pub const ROLES: [&str; 6] = ["Lead", "Fix", "Plan", "Review", "Test", "Monitor"];
pub const MAX_HELPERS: usize = 8;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[repr(usize)]
pub enum Specialty {
    Fix = 1,
    Plan = 2,
    Review = 3,
    Test = 4,
    Monitor = 5,
}
pub const KEYS: [(&str, &str); 16] = [
    ("Project", "o"),
    ("Edit project", "O"),
    ("Task", "n"),
    ("Subtask", "u"),
    ("Rename", "Shift+F2"),
    ("Note", "N"),
    ("Models", "m"),
    ("Review", "r"),
    ("Git", "g"),
    ("Plan", "p"),
    ("Shell", "t"),
    ("Task history", "z"),
    ("Actions", "v"),
    ("Delete", "Delete"),
    ("Restore", "U"),
    ("Dictate", "F8"),
];
pub const REVIEW_KEYS: [(&str, &str); 14] = [
    ("Toggle tests", "t"),
    ("Viewed", "v"),
    ("Comment", "c"),
    ("File note", "C"),
    ("Threads", "d"),
    ("Send feedback", "F"),
    ("Reviewer", "A"),
    ("Refresh", "R"),
    ("History", "g"),
    ("Plan", "p"),
    ("Edit file", "e"),
    ("Previous", "["),
    ("Next", "]"),
    ("Submit", "Ctrl+S"),
];
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub appearance: crate::appearance::Appearance,
    pub setup_complete: bool,
    pub providers: Vec<Provider>,
    pub routes: [Model; 6],
    pub agent_override: Option<Model>,
    pub max_helpers: usize,
    pub keys: BTreeMap<String, String>,
    pub review_keys: BTreeMap<String, String>,
    #[serde(default)]
    pub review_keys_version: u8,
    pub marker: usize,
    pub badge: usize,
}
impl Settings {
    // Preserve older custom shortcuts when adding the shared dictation key.
    pub(crate) fn normalize_dictation_key(&mut self) {
        let free = |k: &str| {
            !self
                .keys
                .iter()
                .any(|(name, v)| name != "Dictate" && v == k)
                && !self.review_keys.values().any(|v| v == k)
        };
        if !free(&self.keys["Dictate"])
            && let Some(key) = (5..=12)
                .map(|i| format!("F{i}"))
                .chain((5..=12).map(|i| format!("Shift+F{i}")))
                .find(|k| free(k))
        {
            self.keys.insert("Dictate".into(), key);
        }
    }
    // Automatic roles only. Review and explicit overrides are fixed choices.
    pub(crate) fn harness_candidates(&self, role: usize) -> Vec<Model> {
        let mut routes = vec![self.routes[role].clone()];
        for i in [0, 1, 2, 4, 5] {
            let other = &self.routes[i];
            if !routes.contains(other) {
                routes.push(other.clone());
            }
        }
        // As before, only configured routes can introduce a paid endpoint.
        for (i, p) in self.providers.iter().enumerate() {
            if p.auto && p.url.is_empty() && !routes.iter().any(|m| m.provider == i) {
                routes.push(Model {
                    provider: i,
                    ..Default::default()
                });
            }
        }
        let mut alternatives = Vec::new();
        routes.retain(|m| {
            let Some(p) = self.providers.get(m.provider) else {
                return false;
            };
            if p.harness_allows(&p.resolve(m).name) {
                return true;
            }
            if p.auto && !alternatives.contains(&m.provider) {
                alternatives.push(m.provider);
            }
            false
        });
        // If a saved route or provider default was turned off, try permitted
        // catalog entries after the remaining configured choices. The normal
        // fallback approval still applies, even on the same provider.
        for i in alternatives {
            let p = &self.providers[i];
            routes.extend(
                p.models
                    .iter()
                    .filter(|name| p.harness_allows(name))
                    .map(|name| Model {
                        provider: i,
                        name: name.clone(),
                        ..Default::default()
                    }),
            );
        }
        routes
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            appearance: Default::default(),
            // Existing settings files predate onboarding. Only a new, real
            // profile starts with setup pending.
            setup_complete: true,
            providers: vec![
                Provider {
                    name: "Codex".into(),
                    cli: "codex".into(),
                    auto: true,
                    ..Default::default()
                },
                Provider {
                    name: "Claude Code".into(),
                    cli: "claude".into(),
                    claude: true,
                    ..Default::default()
                },
                Provider {
                    name: "OpenAI".into(),
                    cli: "codex".into(),
                    url: "https://api.openai.com/v1".into(),
                    key_env: "OPENAI_API_KEY".into(),
                    ..Default::default()
                },
                Provider {
                    name: "Anthropic".into(),
                    cli: "claude".into(),
                    claude: true,
                    url: "https://api.anthropic.com".into(),
                    key_env: "ANTHROPIC_API_KEY".into(),
                    ..Default::default()
                },
            ],
            routes: Default::default(),
            agent_override: None,
            max_helpers: 3,
            review_keys_version: 1,
            review_keys: REVIEW_KEYS
                .iter()
                .map(|(a, k)| (a.to_string(), k.to_string()))
                .collect(),
            keys: KEYS
                .iter()
                .map(|(a, k)| (a.to_string(), k.to_string()))
                .collect(),
            marker: 0,
            badge: 0,
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Message {
    pub role: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ImageLink>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImageLink {
    pub start: usize,
    pub label: String,
    pub path: PathBuf,
    pub mime: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
}
impl ImageLink {
    pub fn file_reference(&self) -> Option<String> {
        self.filename.as_ref().map(|name| {
            format!(
                "{} Local attachment {}. Read the staged copy at {} if needed.",
                self.label,
                serde_json::json!(name),
                serde_json::json!(self.path)
            )
        })
    }
}
impl From<&str> for Message {
    fn from(text: &str) -> Self {
        Self {
            role: "you".into(),
            text: text.into(),
            images: Vec::new(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, Default)]
pub enum State {
    #[default]
    Idle,
    Running,
    Waiting,
    Done,
    Blocked,
    Interrupted,
    Paused,
}
/// Latest request size and effective window. Both may be unknown, especially
/// for a saved conversation from a CLI that only reports cumulative billing.
#[derive(Clone, Copy, Default, Serialize, Deserialize, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct ContextUsage {
    pub used: Option<u64>,
    pub limit: Option<u64>,
}
impl ContextUsage {
    #[cfg(any(test, feature = "fixtures"))]
    pub fn fixture(used: u64) -> Self {
        Self {
            used: Some(used),
            limit: Some(128_000),
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub symbol: String,
    pub color: usize,
    pub status: State,
    pub history: Vec<Message>,
    pub notes: Vec<String>,
    pub model: Model,
    pub reviewer: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub specialty: Option<Specialty>,
    // User-created rows are never reclaimed by the automatic subtask pool.
    pub manual_subtask: bool,
    #[serde(skip)]
    pub streaming: String,
    #[serde(skip)]
    pub connection: String,
    pub context: ContextUsage,
    pub tokens: u64,
    pub thread: String,
    pub thread_provider: String,
    pub thread_tokens: u64,
    pub unread: bool,
    pub progress_at: u64,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub seen_progress: BTreeMap<String, u64>,
}
impl Agent {
    pub fn is_subtask(&self) -> bool {
        self.manual_subtask || self.specialty.is_some()
    }
    pub(crate) fn automatic(&self) -> bool {
        self.specialty.is_some() && !self.manual_subtask
    }
    pub fn route(&self) -> usize {
        if self.reviewer {
            3
        } else {
            self.specialty.map_or(0, |r| r as usize)
        }
    }

    // Pass session metadata to a worker without copying the transcript or notes.
    pub(crate) fn session(&self) -> Self {
        Self {
            id: self.id.clone(),
            name: self.name.clone(),
            thread: self.thread.clone(),
            thread_provider: self.thread_provider.clone(),
            thread_tokens: self.thread_tokens,
            seen_progress: self.seen_progress.clone(),
            model: self.model.clone(),
            context: self.context,
            reviewer: self.reviewer,
            specialty: self.specialty,
            manual_subtask: self.manual_subtask,
            ..Default::default()
        }
    }
    pub fn select_model(&mut self, model: Model) {
        if (self.model.provider, &self.model.name) != (model.provider, &model.name) {
            self.context = ContextUsage::default();
        }
        self.model = model;
    }
    pub fn new(name: impl Into<String>, model: Model) -> Self {
        Self {
            name: name.into(),
            id: id(),
            model,
            ..Default::default()
        }
    }
    pub fn post(&mut self, role: &str, text: impl Into<String>) {
        let text = text.into();
        if role == "monitor"
            && let Some(prev) = self.history.last_mut()
            && prev.role == "monitor"
            && prev.images.is_empty()
            && prev.text.len() + text.len() < 16384
        {
            prev.text.push('\n');
            prev.text.push_str(&text);
            return;
        }
        self.history.push(Message {
            role: role.into(),
            text,
            images: Vec::new(),
        });
    }
    pub fn reset(&mut self) {
        *self = Self {
            name: self.name.clone(),
            symbol: self.symbol.clone(),
            color: self.color,
            reviewer: self.reviewer,
            specialty: self.specialty,
            manual_subtask: self.manual_subtask,
            ..Self::new("", self.model.clone())
        };
    }
}
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Task {
    pub color: usize,
    pub model_override: Option<Model>,
    pub uid: String,
    pub title: String,
    pub agents: Vec<Agent>,
    #[serde(skip)]
    pub context_dirty: bool,
    pub completed: bool,
    pub cancelled: bool,
    pub paused: bool,
    pub dirty: bool,
    pub snapshot: Option<i64>,
    pub approved: Vec<String>,
    pub selected: usize,
}
impl Task {
    // A deleted or restored agent can change which row leads the task.
    pub(crate) fn group_helpers(&mut self) {
        if !self.agents.iter().any(Agent::is_subtask) {
            return;
        }
        if self.lead_index().is_none()
            && let Some(next) = self.agents.iter_mut().find(|a| !a.reviewer)
        {
            next.specialty = None;
            next.manual_subtask = false;
        }
        let Some(lead) = self.lead_index() else {
            return;
        };
        let id = self.agents[lead].id.clone();
        let selected = self.agents.get(self.selected).map(|a| a.id.clone());
        self.agents.sort_by_key(|a| {
            if a.id == id {
                0
            } else if a.is_subtask() {
                1
            } else {
                2
            }
        });
        self.selected = self
            .agents
            .iter()
            .position(|a| Some(&a.id) == selected.as_ref())
            .unwrap_or(0);
    }

    pub fn lead_index(&self) -> Option<usize> {
        self.agents
            .iter()
            .position(|a| !a.reviewer && !a.is_subtask())
    }
    pub fn effective_override<'a>(&'a self, settings: &'a Settings) -> Option<&'a Model> {
        self.model_override
            .as_ref()
            .or(settings.agent_override.as_ref())
    }
    pub fn new(title: impl Into<String>, model: Model) -> Self {
        Self {
            uid: id(),
            title: title.into(),
            agents: vec![Agent::new("main", model)],
            dirty: true,
            ..Default::default()
        }
    }
    pub fn running(&self) -> bool {
        self.agents.iter().any(|a| a.status == State::Running)
    }
    pub fn finished(&self) -> bool {
        self.completed || self.cancelled
    }
    pub fn finish(&mut self, cancelled: bool) {
        self.cancelled = cancelled;
        self.completed = !cancelled;
        self.paused = false;
        for a in &mut self.agents {
            if a.status == State::Paused {
                a.status = State::Interrupted;
                self.context_dirty = true;
            }
        }
    }
}
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Project {
    pub name: String,
    pub color: usize,
    pub tasks: Vec<Task>,
    pub selected: usize,
}
#[derive(Clone, Serialize, Deserialize, Debug)]
pub enum Removed {
    Project(Project),
    Task(String, Task),
    Agent(String, Box<Agent>),
}
#[derive(Clone, Default, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Board {
    pub projects: Vec<Project>,
    pub tab: usize,
    #[serde(alias = "completed")]
    pub show_history: bool,
    pub removed: Vec<Removed>,
}
impl Board {
    pub fn current(&self) -> Option<&Project> {
        self.projects.get(self.tab)
    }
    pub fn task(&self) -> Option<&Task> {
        let p = self.current()?;
        p.tasks.get(p.selected)
    }
    pub fn agent(&self) -> Option<&Agent> {
        let t = self.task()?;
        t.agents.get(t.selected)
    }
    pub fn task_mut(&mut self) -> Option<&mut Task> {
        let p = self.projects.get_mut(self.tab)?;
        p.tasks.get_mut(p.selected)
    }
    pub fn agent_mut(&mut self) -> Option<&mut Agent> {
        let t = self.task_mut()?;
        t.agents.get_mut(t.selected)
    }
    pub fn find_mut(&mut self, uid: &str) -> Option<&mut Task> {
        self.projects
            .iter_mut()
            .flat_map(|p| &mut p.tasks)
            .find(|t| t.uid == uid)
    }
    pub fn locate(&self, id: &str) -> Option<(usize, usize, usize)> {
        for (pi, p) in self.projects.iter().enumerate() {
            for (ti, t) in p.tasks.iter().enumerate() {
                if let Some(ai) = t.agents.iter().position(|a| a.id == id) {
                    return Some((pi, ti, ai));
                }
            }
        }
        None
    }
    pub fn focus(&mut self, pi: usize, ti: usize, ai: usize) {
        self.tab = pi;
        let p = &mut self.projects[pi];
        p.selected = ti;
        let t = &mut p.tasks[ti];
        t.selected = ai;
        t.agents[ai].unread = false;
    }
    pub fn visible(&self, t: &Task) -> bool {
        self.show_history || !t.finished()
    }
    pub fn rows(&self) -> Vec<(usize, usize)> {
        self.current()
            .into_iter()
            .flat_map(|p| &p.tasks)
            .enumerate()
            .filter(|(_, t)| self.visible(t))
            .flat_map(|(i, t)| (0..t.agents.len()).map(move |a| (i, a)))
            .collect()
    }
    pub fn select(&mut self, delta: isize) {
        if self.projects.is_empty() {
            self.tab = 0;
            return;
        }
        self.tab = self.tab.min(self.projects.len() - 1);
        let rows = self.rows();
        let p = &mut self.projects[self.tab];
        if rows.is_empty() {
            p.selected = p.tasks.len();
            return;
        }
        let prev = (
            p.selected,
            p.tasks.get(p.selected).map_or(0, |t| t.selected),
        );
        let i = rows
            .iter()
            .position(|r| *r == prev)
            .unwrap_or_default()
            .saturating_add_signed(delta)
            .min(rows.len() - 1);
        let (t, a) = rows[i];
        self.focus(self.tab, t, a)
    }
    pub fn recover(&mut self) -> Result<()> {
        for p in &mut self.projects {
            for t in &mut p.tasks {
                ensure!(
                    t.uid.len() == 16 && t.uid.bytes().all(|c| c.is_ascii_hexdigit()),
                    "Invalid task ID"
                );
                // Old boards could combine outcomes or finish a paused task.
                // Serde ignores the retired archive flag, preserving the actual outcome.
                if t.finished() {
                    t.finish(t.cancelled);
                }
                let mut has_lead = false;
                for a in &mut t.agents {
                    // Legacy boards stored additional user-created agents as peers.
                    if !a.reviewer && !a.is_subtask() {
                        a.manual_subtask = has_lead;
                        has_lead = true;
                    }
                    // Compact readings from boards saved before log grouping.
                    if a.history
                        .windows(2)
                        .any(|p| p[0].role == "monitor" && p[1].role == "monitor")
                    {
                        for m in std::mem::take(&mut a.history) {
                            if m.role == "monitor" && m.images.is_empty() {
                                a.post("monitor", m.text);
                            } else {
                                a.history.push(m);
                            }
                        }
                    }
                    if a.status == State::Running {
                        t.context_dirty = true;
                        a.status = State::Interrupted;
                        a.post("system", "Previous run interrupted. Enter to continue.");
                    }
                }
                t.group_helpers();
            }
        }
        self.select(0);
        Ok(())
    }
    pub fn template(&self) -> Self {
        let mut out = Self {
            tab: self.tab,
            ..Default::default()
        };
        for p in &self.projects {
            let mut proj = Project {
                name: p.name.clone(),
                color: p.color,
                ..Default::default()
            };
            for t in p.tasks.iter().filter(|t| !t.finished()) {
                let agents = t
                    .agents
                    .iter()
                    .filter(|a| !a.automatic())
                    .map(|a| Agent {
                        name: a.name.clone(),
                        symbol: a.symbol.clone(),
                        color: a.color,
                        reviewer: a.reviewer,
                        manual_subtask: a.manual_subtask,
                        specialty: a.specialty,
                        ..Agent::new("", a.model.clone())
                    })
                    .collect();
                proj.tasks.push(Task {
                    color: t.color,
                    model_override: t.model_override.clone(),
                    title: format!("Task {}", proj.tasks.len() + 1),
                    uid: id(),
                    agents,
                    dirty: true,
                    ..Default::default()
                });
            }
            out.projects.push(proj)
        }
        out
    }
    #[cfg(any(test, feature = "fixtures"))]
    pub fn fixture() -> Self {
        let mut out = Self::default();
        for (i, name) in [
            "Checkout",
            "Studio",
            "Infra",
            "Search",
            "Mobile",
            "Analytics",
        ]
        .iter()
        .enumerate()
        {
            let mut p = Project {
                name: name.to_string(),
                color: i + 1,
                ..Default::default()
            };
            for (j, title) in [
                "Prevent duplicate charges",
                "Restore saved carts",
                "Check deployment",
                "Account export",
            ]
            .iter()
            .take(if i == 0 { 4 } else { i % 3 + 1 })
            .enumerate()
            {
                let mut t = Task::new(*title, Model::default());
                t.agents.clear();
                for k in 0..=(i + j) % 3 {
                    let n = i * 4 + j + k;
                    let mut a = Agent::new(
                        [
                            "Theo", "Maya", "Jules", "Kim", "Sam", "Nora", "Liam", "Iris",
                        ][(j * 3 + k + i) % 8],
                        Model {
                            provider: 0,
                            name: ["gpt-5.3-codex", "gpt-5-mini", "gpt-5.4"][n % 3].into(),
                            effort: ["high", "low", "medium"][n % 3].into(),
                        },
                    );
                    a.tokens = 1682 + 3600 * n as u64;
                    a.context = ContextUsage::fixture(a.tokens);
                    a.status = [State::Done, State::Waiting, State::Running, State::Idle][n % 4];
                    a.post("you", *title);
                    let output = match a.status {
                        State::Waiting => {
                            "Should retries reuse the same payment key?\nA) Reuse it\nB) Start a fresh attempt"
                        }
                        State::Running => "Monitoring checkout latency. First reading 186 ms.",
                        State::Idle => "Ready for instructions.",
                        _ if (i, j, k) == (0, 0, 0) => concat!(
                            "Retries now return the **original charge**. *All 38 checks passed.*\n\n",
                            "### Checks by service\n\n",
                            "| Check | Result | Tests |\n",
                            "| --- | --- | ---: |\n",
                            "| Checkout | Reuses the original key | 16 |\n",
                            "| Payments | Returns the prior charge | 14 |\n",
                            "| Worker | Skips duplicate deliveries | 8 |\n\n",
                            "checkout-web/src/checkout.ts:61\n",
                            "payments-api/payments/charge.py:61\n",
                            "order-worker/src/dispatch.rs:61\n\n",
                            "[Idempotent requests](https://docs.stripe.com/api/idempotent_requests)\n",
                            "https://developer.mozilla.org/en-US/docs/Glossary/Idempotent"
                        ),
                        _ => {
                            "Updated the checkout, API and worker. Replaying a request now returns the original charge. All 38 checks passed. Press r to review."
                        }
                    };
                    a.post("agent", output);
                    t.agents.push(a)
                }
                p.tasks.push(t);
            }
            out.projects.push(p)
        }
        out
    }
}
pub struct Workspace {
    pub home: PathBuf,
    pub dir: PathBuf,
    pub root: PathBuf,
    #[cfg(any(test, feature = "fixtures"))]
    pub fixture: bool,
    _guard: File,
    #[cfg(any(test, feature = "fixtures"))]
    _temp: Option<tempfile::TempDir>,
}
impl Workspace {
    pub fn open(root: Option<PathBuf>) -> Result<Self> {
        let folder = root.as_deref().unwrap_or(Path::new("."));
        ensure!(!folder.as_os_str().is_empty(), "Missing workspace folder");
        Self::at(
            home()?,
            folder
                .canonicalize()
                .context("Cannot open workspace folder")?,
        )
    }
    #[cfg(any(test, feature = "fixtures"))]
    pub fn fixture() -> Result<Self> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().to_owned();
        let mut ws = Self::at(root.clone(), root)?;
        ws.fixture = true;
        ws._temp = Some(temp);
        Ok(ws)
    }
    fn at(home: PathBuf, root: PathBuf) -> Result<Self> {
        private(&home)?;
        ensure!(root.is_dir(), "Choose a directory");
        let layout = root.join(".cdesk-rust");
        private(&layout).with_context(|| {
            format!(
                "Cannot open {}. Choose a writable folder with --workspace FOLDER.",
                layout.display()
            )
        })?;
        ensure!(!crate::vcs::linked(&layout), "Linked workspace directory");
        let ignore = layout.join(".gitignore");
        if !ignore.try_exists()? {
            File::create_new(ignore)?.write_all(b"*\n")?;
        }
        use sha2::{Digest, Sha256};
        let key = format!("{:x}", Sha256::digest(root.to_string_lossy().as_bytes()));
        let dir = home.join("workspaces").join(key);
        private(&dir)?;
        let guard = lock(&dir.join("board.lock"))?;
        Ok(Self {
            home,
            dir,
            root,
            #[cfg(any(test, feature = "fixtures"))]
            fixture: false,
            _guard: guard,
            #[cfg(any(test, feature = "fixtures"))]
            _temp: None,
        })
    }
    pub(crate) fn is_fixture(&self) -> bool {
        #[cfg(any(test, feature = "fixtures"))]
        {
            self.fixture
        }
        #[cfg(not(any(test, feature = "fixtures")))]
        {
            false
        }
    }
    pub fn save_board(&self, board: &Board) -> Result<()> {
        save(&self.dir.join("board.json"), board)?;
        self.save_layout(board)
    }
    pub(crate) fn save_layout(&self, board: &Board) -> Result<()> {
        let dir = self.root.join(".cdesk-rust");
        ensure!(!crate::vcs::linked(&dir), "Workspace folder moved");
        let projects: Vec<_> = board
            .projects
            .iter()
            .map(|p| {
                let tasks: Vec<_> = p
                    .tasks
                    .iter()
                    .map(|t| {
                        serde_json::json!({
                            "uid": t.uid, "color": t.color, "agent": t.selected,
                            "completed": t.completed, "cancelled": t.cancelled
                        })
                    })
                    .collect();
                serde_json::json!({
                    "name": p.name, "color": p.color, "selected": p.selected, "tasks": tasks
                })
            })
            .collect();
        save(
            &dir.join("workspace.json"),
            &serde_json::json!({"tab":board.tab,"projects":projects}),
        )
    }
    pub fn db(&self) -> PathBuf {
        self.dir.join("reviews.sqlite")
    }
    pub fn task_dir(&self, uid: &str) -> PathBuf {
        self.home.join("tasks").join(uid)
    }
    pub fn board(&self) -> Result<Board> {
        #[cfg(any(test, feature = "fixtures"))]
        if self.fixture {
            let board = Board::fixture();
            // Use the same source and line numbers as the fixture review.
            let base = self.task_dir(&board.task().unwrap().uid).join("work");
            for change in crate::capture::sample() {
                let file = base.join(change.repo).join(change.path);
                private(file.parent().unwrap())?;
                File::create_new(file)?.write_all(change.new.text.as_bytes())?;
            }
            return Ok(board);
        }
        let path = self.dir.join("board.json");
        let mut b: Board = if path.exists() {
            read(&path)?
        } else {
            Board::default()
        };
        b.recover()?;
        Ok(b)
    }
    pub fn settings_path(&self) -> PathBuf {
        self.home.join("settings.json")
    }
    pub fn settings(&self) -> Result<Settings> {
        let path = self.settings_path();
        if path.exists() {
            let mut cfg: Settings = read(&path)?;
            cfg.max_helpers = cfg.max_helpers.min(MAX_HELPERS);
            // Migrate the old default once. Keep any deliberate remap made later.
            if cfg.review_keys_version == 0 {
                if cfg.review_keys.get("Submit").is_some_and(|key| key == "S") {
                    cfg.review_keys.remove("Submit");
                }
                cfg.review_keys_version = 1;
            }
            if let Some(key) = cfg.keys.remove("Show complete") {
                cfg.keys.entry("Task history".to_owned()).or_insert(key);
            }
            if let Some(old) = cfg.keys.remove("Agent")
                && old != "a"
            {
                cfg.keys.entry("Subtask".to_owned()).or_insert(old);
            }
            if cfg.keys.get("Restore").is_some_and(|k| k == "u")
                && !cfg.keys.contains_key("Subtask")
            {
                let key = if cfg.keys.values().any(|k| k == "U") {
                    "Ctrl+z"
                } else {
                    "U"
                };
                cfg.keys.insert("Restore".into(), key.into());
            }
            if !cfg.keys.contains_key("Subtask") && cfg.keys.values().any(|k| k == "u") {
                cfg.keys.insert("Subtask".into(), "a".into());
            }
            // Retired actions must not shadow new bindings in an older workspace.
            cfg.keys
                .retain(|name, _| KEYS.iter().any(|(action, _)| action == name));
            cfg.review_keys
                .retain(|name, _| REVIEW_KEYS.iter().any(|(action, _)| action == name));
            for (name, key) in KEYS {
                cfg.keys.entry(name.to_string()).or_insert(key.into());
            }
            for (name, key) in REVIEW_KEYS {
                cfg.review_keys
                    .entry(name.to_string())
                    .or_insert(key.into());
            }
            cfg.normalize_dictation_key();
            return Ok(cfg);
        }
        let s = Settings {
            setup_complete: false,
            ..Default::default()
        };
        #[cfg(any(test, feature = "fixtures"))]
        if self.fixture {
            let mut s = s;
            s.setup_complete = true;
            for p in &mut s.providers {
                if p.url.is_empty() {
                    p.weekly =
                        crate::metrics::WeeklyUsage::new(if p.claude { 38.0 } else { 62.0 }, None);
                }
                p.models = if p.claude {
                    vec!["claude-sonnet-4".into(), "claude-opus-4".into()]
                } else {
                    vec![
                        "gpt-5.3-codex".into(),
                        "gpt-5-mini".into(),
                        "gpt-5.4".into(),
                    ]
                };
                p.preferred_model.clone_from(&p.models[0]);
                for name in &p.models {
                    p.preferred_efforts.insert(name.clone(), "medium".into());
                }
            }
            return Ok(s);
        }
        Ok(s)
    }
}
