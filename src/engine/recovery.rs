//! One recovery budget per logical turn. A retry never goes through model routing.
use super::*;
use std::collections::{BTreeSet, VecDeque};

const BACKOFF: &[u64] = &[2, 4, 8, 16, 32, 60, 60, 60];
const CONTINUE: &str = "The provider connection was interrupted. Resume the previous request in this same conversation. Verify what already happened from the transcript and current state before proceeding. Never repeat a completed operation, assume approval or repeat an action whose outcome is uncertain. If context is missing or an outcome cannot be verified, stop and ask. Keep the original scope, constraints and response format.";

#[derive(Debug)]
pub(super) struct NetworkFailure;
impl std::fmt::Display for NetworkFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Provider connection interrupted")
    }
}

// Only inspect provider error envelopes. Tool output and model text can contain
// arbitrary descriptions of network errors and must never trigger a replay.
fn transient(error: &Value) -> bool {
    if error.is_null() {
        return false;
    }
    let s = error.to_string().to_ascii_lowercase();
    // Match status fields and HTTP error messages, never digits in a request ID.
    static STATUS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#"(?:\bhttp(?:/\d(?:\.\d)?)?|status(?:[ _]?code)?|\bapi error)"?[:= ]+([45]\d\d)\b"#,
        )
        .unwrap()
    });
    let status = STATUS.captures(&s).and_then(|c| c[1].parse::<u16>().ok());
    let has = |values: &[&str]| values.iter().any(|v| s.contains(v));
    if matches!(status, Some(400..=499) if status != Some(408))
        || has(&[
            "unauthorized",
            "forbidden",
            "invalid api key",
            "authentication",
            "permission denied",
            "invalid_api_key",
            "quota",
            "rate limit",
            "ratelimit",
            "rate_limit",
            "usage limit",
            "usagelimit",
            "billing",
            "context length",
            "contextwindow",
            "certificate",
        ])
    {
        return false;
    }
    matches!(status, Some(408 | 502..=504))
        || has(&[
            "stream disconnected",
            "reconnecting",
            "responsestreamdisconnected",
            "connectionfailed",
            "responsestreamconnectionfailed",
            "responsetoomanyfailedattempts",
            "connection reset",
            "connection refused",
            "connectionrefused",
            "unable to connect",
            "connection closed",
            "connection failed",
            "connection error",
            "connection_error",
            "connection aborted",
            "connection timed out",
            "connect timeout",
            "network error",
            "network is unreachable",
            "network request failed",
            "network_error",
            "timed out waiting for",
            "request timed out",
            "request timeout",
            "request_timeout",
            "error sending request",
            "failed to connect",
            "could not connect",
            "failed to fetch",
            "dns error",
            "dns lookup",
            "failed to lookup address",
            "name resolution",
            "econnreset",
            "econnrefused",
            "etimedout",
            "enotfound",
            "enetunreach",
            "eai_again",
            "socket hang up",
            "stream idle timeout",
            "websocket disconnected",
            "websocket closed",
            "service unavailable",
            "bad gateway",
            "gateway timeout",
        ])
}

#[derive(Default)]
pub(super) struct Recovery {
    pub queued: VecDeque<Message>,
    pub pending: BTreeSet<u64>,
    pub submitted: bool,
    pub accepted: bool,
    pub unsafe_to_retry: bool,
    pub partial: String,
    tools: BTreeSet<String>,
    last_activity: Option<Instant>,
    retry_since: Option<Instant>,
    terminal: bool,
    label: String,
}

impl Recovery {
    pub fn reconnecting(&self) -> bool {
        self.retry_since.is_some()
    }

    fn label(&mut self, run: &Run, next: String) {
        if self.label != next {
            self.label.clone_from(&next);
            run.emit(Update::Connection(next));
        }
    }

    pub fn progress(&mut self, run: &Run) {
        self.last_activity = Some(Instant::now());
        self.retry_since = None;
        self.terminal = false;
        if !self.label.is_empty() {
            self.label(run, String::new());
        }
    }

    pub fn network(&self, error: &Value) -> bool {
        transient(error) || (self.retry_since.is_some() && error.is_null())
    }

    pub fn observe(&mut self, run: &Run, v: &Value, claude: bool) {
        let p = &v["params"];
        let item = &p["item"];
        let method = text(&v["method"]);
        let api_retry = claude && v["type"] == "system" && v["subtype"] == "api_retry";
        if (api_retry && transient(v)) || (method == "error" && transient(&p["error"])) {
            self.retry_since.get_or_insert_with(Instant::now);
            self.terminal = !api_retry && p["willRetry"] == false;
            self.label(run, "Reconnecting".into());
            return;
        }
        if claude {
            match text(&v["type"]) {
                "assistant" | "user" | "stream_event" | "tool_progress" => {
                    if let Some(items) = v["message"]["content"].as_array() {
                        for part in items {
                            match text(&part["type"]) {
                                "tool_use" => {
                                    self.tools.insert(text(&part["id"]).into());
                                }
                                "tool_result" => {
                                    self.tools.remove(text(&part["tool_use_id"]));
                                }
                                _ => {}
                            }
                        }
                    }
                }
                "system" if v["subtype"] == "init" => {}
                _ => return,
            }
        } else {
            match method {
                "item/started"
                    if matches!(
                        text(&item["type"]),
                        "commandExecution"
                            | "mcpToolCall"
                            | "fileChange"
                            | "dynamicToolCall"
                            | "webSearch"
                    ) =>
                {
                    self.tools.insert(text(&item["id"]).into());
                }
                "item/completed" => {
                    self.tools.remove(text(&item["id"]));
                }
                "turn/started" => {}
                m if m.starts_with("item/") => {}
                "" if v["id"].as_u64().is_some_and(|id| id <= 3) => {}
                _ => return,
            }
        }
        self.progress(run);
    }

    // Do not count unrelated account notifications or repeated retry messages as progress.
    fn status(&self, now: Instant) -> Result<String> {
        let quiet = now
            .duration_since(self.last_activity.unwrap_or(now))
            .as_secs();
        if let Some(since) = self.retry_since {
            if self.tools.is_empty()
                && now.duration_since(since).as_secs() >= if self.terminal { 5 } else { 180 }
            {
                bail!(NetworkFailure);
            }
            return Ok("Reconnecting".into());
        }
        if quiet < 60 {
            return Ok(String::new());
        }
        if !self.tools.is_empty() {
            return Ok(format!("Tool {}m", quiet / 60));
        }
        ensure!(
            quiet < 600,
            "No provider progress for 10 minutes. Check the last action and send a follow-up to resume."
        );
        Ok(format!("Quiet {}m", quiet / 60))
    }

    pub fn tick(&mut self, run: &Run) -> Result<()> {
        self.label(run, self.status(Instant::now())?);
        Ok(())
    }

    fn wait(&mut self, run: &Run, seconds: u64) -> Result<()> {
        let end = Instant::now() + Duration::from_secs(seconds);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            self.label(run, format!("Retry {}s", left.as_secs() + 1));
            match run.input.recv_timeout(left.min(Duration::from_secs(1))) {
                Ok(Control::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                    bail!(Stopped("Stopped"))
                }
                Ok(Control::Steer(note)) => self.queued.push_back(note),
                _ => {}
            }
        }
    }
}

impl Run {
    pub(super) fn turn(
        &mut self,
        m: &Model,
        p: &Provider,
        catalog: &Path,
        prompt: &str,
        images: &[ImageLink],
    ) -> Result<String> {
        let mut recovery = Recovery::default();
        let mut resume = false;
        let mut delays = BACKOFF.iter();
        loop {
            recovery.last_activity = Some(Instant::now());
            let result = if resume {
                self.attempt(m, p, catalog, CONTINUE, &[], &mut recovery)
            } else {
                self.attempt(m, p, catalog, prompt, images, &mut recovery)
            };
            let Err(error) = result else {
                if !recovery.pending.is_empty() || !recovery.queued.is_empty() {
                    self.say(
                        "system",
                        "Turn ended before steering was confirmed. Check your last message.",
                    );
                }
                return result;
            };
            if !error.is::<NetworkFailure>() {
                if !error.is::<Stopped>()
                    && (!recovery.queued.is_empty() || !recovery.pending.is_empty())
                {
                    self.say(
                        "system",
                        "Steering was not confirmed. Check your last message before resending.",
                    );
                }
                return Err(error);
            }
            self.emit(Update::Stream(String::new()));
            let stop = |reason: &str| {
                let mut detail = reason.to_owned();
                if !recovery.queued.is_empty() {
                    detail.push_str(" Queued steering was not sent.");
                }
                self.blocker(&recovery.partial, &detail)
            };
            if !recovery.pending.is_empty()
                || recovery.unsafe_to_retry
                || !recovery.tools.is_empty()
                || (recovery.submitted && (!recovery.accepted || self.agent.thread.is_empty()))
            {
                return Err(stop(
                    "Connection lost. Delivery or the last action is uncertain. Check it before resuming. No automatic retry.",
                ));
            }
            let Some(&delay) = delays.next() else {
                return Err(stop(&format!(
                    "Still disconnected after {} retries. Check the connection and your last message before resuming.",
                    BACKOFF.len()
                )));
            };
            resume |= recovery.accepted;
            recovery.wait(self, delay)?;
            recovery = Recovery {
                partial: recovery.partial,
                queued: recovery.queued,
                label: recovery.label,
                ..Recovery::default()
            };
            recovery.label(self, "Connecting".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_retry_transient_provider_errors() {
        for error in [
            json!({"message":"stream disconnected before completion"}),
            json!({"message":"Reconnecting... 2/5"}),
            json!({"codexErrorInfo":{"responseStreamDisconnected":{"httpStatusCode":503}}}),
            json!("API Error: Unable to connect to API (ConnectionRefused)"),
            json!("unexpected status 502 Bad Gateway"),
            json!({"status":504}),
            json!("getaddrinfo ENOTFOUND example.invalid"),
        ] {
            assert!(transient(&error), "{error}");
        }
        for error in [
            json!("project not found, request 503110"),
            json!("authentication failed: connection reset"),
            json!("error sending request: invalid certificate"),
            json!({"message":"stream disconnected","httpStatusCode":429}),
            json!("unexpected status 403: error sending request"),
            json!("invalid API key"),
            json!("usage limit, reconnecting"),
            json!("network request denied by sandbox"),
        ] {
            assert!(!transient(&error), "{error}");
        }
    }

    #[test]
    fn silence_watchdog_spares_tools_and_bounds_reconnects() {
        let start = Instant::now();
        let mut r = Recovery {
            last_activity: Some(start),
            ..Default::default()
        };
        let after = |secs| start + Duration::from_secs(secs);
        assert_eq!(r.status(after(59)).unwrap(), "");
        assert_eq!(r.status(after(60)).unwrap(), "Quiet 1m");
        assert!(r.status(after(600)).is_err());
        r.tools.insert("build".into());
        assert_eq!(r.status(after(3600)).unwrap(), "Tool 60m");
        r.tools.clear();
        r.retry_since = Some(start);
        assert_eq!(r.status(after(179)).unwrap(), "Reconnecting");
        assert!(r.status(after(180)).unwrap_err().is::<NetworkFailure>());
        r.terminal = true;
        assert!(r.status(after(5)).unwrap_err().is::<NetworkFailure>());
    }
}
