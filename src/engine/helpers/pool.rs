//! The lead chooses relevance. The board owns identity, availability and limits.
use super::*;
use crate::task_context::compact;
use std::cmp::Reverse;

type Live = HashMap<String, Sender<Control>>;

#[derive(Debug, Default, Deserialize, Serialize)]
pub struct SubtaskTarget {
    #[serde(default)]
    pub name: String,
    // Routing hints belong to the board. The worker gets its actual name.
    #[serde(default, skip_serializing)]
    reuse: Option<String>,
    #[serde(default, skip_serializing)]
    fresh: bool,
}

impl SubtaskTarget {
    pub(crate) fn monitor() -> Self {
        Self {
            name: "Monitor".into(),
            ..Self::default()
        }
    }

    // An explicit request must never silently resume a different conversation.
    pub(super) fn rank(&self, a: &Agent, op: Specialty) -> Option<u8> {
        if self.fresh || a.specialty != Some(op) {
            return None;
        }
        if let Some(name) = &self.reuse {
            return a.name.eq_ignore_ascii_case(name).then_some(0);
        }
        Some(if a.name.eq_ignore_ascii_case(&self.name) {
            1
        } else {
            2
        })
    }
}

fn available(a: &Agent, live: &Live) -> bool {
    matches!(
        a.status,
        State::Idle | State::Done | State::Blocked | State::Interrupted
    ) && !live.contains_key(&a.id)
}

fn state(a: &Agent, live: &Live) -> &'static str {
    match a.status {
        State::Waiting => "waiting",
        State::Paused => "paused",
        _ if available(a, live) && a.manual_subtask => "idle",
        _ if available(a, live) => "available",
        _ => "working",
    }
}

pub(super) fn idle(a: &Agent, live: &Live) -> bool {
    a.automatic() && !a.reviewer && available(a, live)
}

// Use existing assignment messages so saved tasks work without a migration.
// Never quote a user's private conversation, notes, attachments or raw logs.
fn focus(a: &Agent, lead: &str) -> String {
    let history = || {
        a.history
            .iter()
            .rev()
            .take(64)
            .filter(|m| m.images.is_empty())
    };
    if a.automatic()
        && let Some(msg) = history().take_while(|m| m.role != "you").find(|m| {
            m.role == lead && !matches!(m.role.as_str(), "you" | "agent" | "monitor" | "system")
        })
    {
        let prefix = format!("{} · ", ROLES[a.route()]);
        return compact(msg.text.strip_prefix(&prefix).unwrap_or(&msg.text), 96);
    }
    history()
        .find(|m| m.role == "agent")
        .map(|m| compact(crate::reports::summary(&m.text).unwrap_or(&m.text), 96))
        .unwrap_or_default()
}

pub(crate) fn roster(task: &Task, live: &Live) -> String {
    let Some(lead) = task.lead_index() else {
        return String::new();
    };
    let subtasks = task.agents.iter().filter(|a| a.is_subtask() && !a.reviewer);
    let automatic = subtasks.clone().filter(|a| a.automatic()).take(MAX_HELPERS);
    let manual = subtasks.filter(|a| a.manual_subtask).take(MAX_HELPERS);
    let mut rows = String::new();
    for a in automatic.chain(manual) {
        let role = if a.manual_subtask {
            "manual"
        } else {
            ROLES[a.route()]
        };
        let row = json!([
            compact(&a.name, 40),
            role,
            state(a, live),
            focus(a, &task.agents[lead].name)
        ]);
        rows.push('\n');
        rows.push_str(&row.to_string());
    }
    rows
}

pub(crate) fn reserve(
    task: &mut Task,
    live: &Live,
    limit: usize,
    operation: Specialty,
    target: &SubtaskTarget,
) -> Option<usize> {
    let lead = task.lead_index()?;
    let limit = limit.min(MAX_HELPERS);
    let pool = task
        .agents
        .iter()
        .enumerate()
        .filter(|(_, a)| a.automatic());
    if pool.clone().filter(|(_, a)| !idle(a, live)).count() >= limit {
        return None;
    }
    // Recheck at reservation time. The lead may have seen an older roster.
    let returning = pool
        .clone()
        .filter(|(_, a)| idle(a, live))
        .filter_map(|(i, a)| Some((target.rank(a, operation)?, Reverse(a.progress_at), i)))
        .min();
    let index = if let Some((_, _, i)) = returning {
        // Keep the sidebar name, thread, token meter and context receipts.
        i
    } else {
        let index = if pool.clone().count() < limit {
            let index = lead
                + 1
                + task.agents[lead + 1..]
                    .iter()
                    .take_while(|a| a.automatic())
                    .count();
            task.agents.insert(index, Agent::new("", Model::default()));
            if task.selected >= index {
                task.selected += 1;
            }
            index
        } else {
            // Retain public history when recycling the least recently active row.
            pool.filter(|(_, a)| idle(a, live))
                .min_by_key(|(_, a)| a.progress_at)?
                .0
        };
        let mut name = target.name.clone();
        let mut n = 1;
        while task
            .agents
            .iter()
            .enumerate()
            .any(|(i, a)| i != index && a.name.eq_ignore_ascii_case(&name))
        {
            n += 1;
            name = format!("{}{n}", target.name.chars().take(10).collect::<String>());
        }
        let agent = &mut task.agents[index];
        agent.name = name;
        agent.specialty = Some(operation);
        agent.thread.clear();
        agent.thread_provider.clear();
        agent.thread_tokens = 0;
        agent.context = ContextUsage::default();
        agent.seen_progress.clear();
        index
    };
    let agent = &mut task.agents[index];
    agent.status = State::Running;
    agent.unread = false;
    Some(index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn specialist(name: &str, op: Specialty) -> Agent {
        let mut a = Agent::new(name, Model::default());
        a.specialty = Some(op);
        a.status = State::Done;
        a.thread = format!("{name}-thread");
        a.thread_provider = "connection".into();
        a.thread_tokens = 51;
        a.seen_progress.insert("lead".into(), 2);
        a
    }

    #[test]
    fn protect_unavailable_manual_and_prepr_rows_even_if_explicitly_named() {
        let mut task = Task::new("Testing", Model::default());
        let mut live = Live::new();
        for (name, status) in [
            ("Ask", State::Waiting),
            ("Later", State::Paused),
            ("Busy", State::Running),
            ("Live", State::Done),
        ] {
            let mut a = specialist(name, Specialty::Review);
            a.status = status;
            if name == "Live" {
                live.insert(a.id.clone(), mpsc::channel().0);
            }
            task.agents.push(a);
        }
        let mut manual = specialist("Mine", Specialty::Review);
        manual.manual_subtask = true;
        manual.post("you", "PRIVATE");
        manual.notes.push("PRIVATE".into());
        task.agents.push(manual);
        let mut reviewer = Agent::new("PrePR", Model::default());
        reviewer.reviewer = true;
        task.agents.push(reviewer);
        let list = roster(&task, &live);
        assert!(list.contains(r#"["Ask","Review","waiting""#));
        assert!(list.contains(r#"["Live","Review","working""#));
        assert!(list.contains(r#"["Mine","manual""#));
        assert!(!list.contains("PRIVATE") && !list.contains("PrePR"));
        let target = SubtaskTarget {
            name: "Check".into(),
            reuse: Some("Ask".into()),
            fresh: false,
        };
        assert!(reserve(&mut task, &live, 4, Specialty::Review, &target).is_none());
        let i = reserve(&mut task, &live, 5, Specialty::Review, &target).unwrap();
        assert!(task.agents[i].thread.is_empty());
        assert_eq!(task.agents[1].status, State::Waiting);
        assert_eq!(task.agents[1].thread, "Ask-thread");
        assert_eq!(task.agents.len(), 8);
    }

    #[test]
    fn exact_name_beats_recency_and_parallel_jobs_keep_their_own_threads() {
        let mut task = Task::new("Testing", Model::default());
        let mut live = Live::new();
        let mut first = specialist("Audit", Specialty::Review);
        first.progress_at = 2;
        task.agents.push(first);
        task.agents.push(specialist("Safety", Specialty::Review));
        let target = SubtaskTarget {
            name: "safety".into(),
            ..Default::default()
        };
        assert_eq!(
            reserve(&mut task, &live, 2, Specialty::Review, &target),
            Some(2)
        );
        task.agents[2].status = State::Done;
        let jobs = jobs(
            r#"[
            {"operation":"Review","name":"Other","goal":"generic"},
            {"operation":"Review","name":"Check","reuse":"Audit","goal":"related"}
        ]"#,
            2,
        )
        .unwrap();
        let (reply, rx) = mpsc::channel();
        Recruitment {
            jobs,
            limit: 2,
            reply,
        }
        .assign(&mut task, &mut live);
        let workers = rx.recv().unwrap();
        assert_eq!(workers.len(), 2);
        assert!(
            workers
                .iter()
                .any(|w| w.job.goal == "related" && w.agent.thread == "Audit-thread")
        );
        assert!(
            workers
                .iter()
                .any(|w| w.job.goal == "generic" && w.agent.thread == "Safety-thread")
        );
    }

    #[test]
    fn monitor_reuses_its_session_and_fresh_work_clears_it_at_capacity() {
        let mut task = Task::new("Testing", Model::default());
        let live = Live::new();
        task.agents.push(specialist("Boot", Specialty::Monitor));
        let mut target = SubtaskTarget::monitor();
        assert_eq!(
            reserve(&mut task, &live, 1, Specialty::Monitor, &target),
            Some(1)
        );
        assert_eq!(task.agents[1].name, "Boot");
        assert_eq!(task.agents[1].thread, "Boot-thread");
        assert_eq!(task.agents[1].thread_tokens, 51);
        task.agents[1].status = State::Done;
        target.fresh = true;
        target.name = "Boot".into();
        assert_eq!(
            reserve(&mut task, &live, 1, Specialty::Monitor, &target),
            Some(1)
        );
        let a = &task.agents[1];
        assert!(a.thread.is_empty() && a.thread_provider.is_empty() && a.seen_progress.is_empty());
        assert_eq!(a.thread_tokens, 0);
    }
}
