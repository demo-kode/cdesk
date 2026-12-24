use super::*;
use crate::metrics::WeeklyUsage;

// Use the ordinary account bucket. A second window may be shorter than a
// week, and a model-specific allowance can arrive after the account update.
pub(super) fn codex(payload: &Value) -> Option<WeeklyUsage> {
    let limits = payload["rateLimitsByLimitId"]
        .get("codex")
        .unwrap_or(&payload["rateLimits"]);
    if limits["limitId"].as_str().is_some_and(|id| id != "codex") {
        return None;
    }
    ["primary", "secondary"].into_iter().find_map(|window| {
        let row = &limits[window];
        if row["windowDurationMins"].as_u64()? != 7 * 24 * 60 {
            return None;
        }
        WeeklyUsage::new(row["usedPercent"].as_f64()?, row["resetsAt"].as_u64())
    })
}

pub(super) fn claude(info: &Value) -> Option<WeeklyUsage> {
    if info["rateLimitType"] != "seven_day" {
        return None;
    }
    let fraction = info["utilization"].as_f64()?;
    if !(0.0..=1.0).contains(&fraction) {
        return None;
    }
    WeeklyUsage::new(fraction * 100.0, info["resetsAt"].as_u64())
}

// No thread, prompt, tool server, or model inference is needed for a quota read.
pub(crate) fn read_weekly(home: &Path, provider: &Provider) -> Result<Option<WeeklyUsage>> {
    let mut cmd = cli(provider, home)?;
    cmd.current_dir(home)
        .args(["-c", "mcp_servers={}", "app-server", "--listen", "stdio://"]);
    let mut proc = Process::spawn(&mut cmd)?;
    proc.initialize()?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        let Some(v) = proc.packet()? else { continue };
        if !v["method"].is_null() {
            continue;
        }
        if v["id"] == 1 && v["error"].is_null() {
            proc.write(json!({"method":"initialized","params":{}}))?;
            proc.rpc(
                "account/rateLimits/read",
                json!({"excludeResetCreditDetails":true}),
                2,
            )?;
        } else if v["id"] == 2 {
            return Ok(codex(&v["result"]));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn account_window_is_selected_by_duration_and_scope() {
        let week = json!({"windowDurationMins":10080,"usedPercent":32});
        let day = json!({"windowDurationMins":1440,"usedPercent":91});
        let account = json!({"rateLimits":{"primary":day,"secondary":day},"rateLimitsByLimitId":{"codex":{"primary":week}}});
        assert_eq!(codex(&account).unwrap().used(), Some(32));
        assert!(codex(&json!({"rateLimits":{"secondary":day}})).is_none());
        assert!(codex(&json!({"rateLimits":{"limitId":"other-model","secondary":week}})).is_none());
        assert!(codex(&json!({"rateLimits":{"secondary":{"usedPercent":18}}})).is_none());
        assert!(claude(&json!({"rateLimitType":"seven_day"})).is_none());
        assert_eq!(
            claude(&json!({"rateLimitType":"seven_day","utilization":0.0}))
                .unwrap()
                .used(),
            Some(0)
        );
    }
}
