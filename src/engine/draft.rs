//! A separate, short-lived review-model call. Never connect repository tools,
//! resume a coding session or interpret agent actions in the generated text.
use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) fn request(
    home: &Path,
    cfg: &Settings,
    model: &Model,
    prompt: &str,
    cancel: &AtomicBool,
) -> Result<String> {
    let p = cfg
        .providers
        .get(model.provider)
        .context("Review connection missing")?;
    if let Some(reason) = unavailable(p, model, home, prompt.len(), now()) {
        bail!("{reason}")
    }
    let key = secrets::load(home, p)?;
    let temp = tempfile::tempdir()?;
    let mut cmd = cli(p, home)?;
    cmd.current_dir(temp.path());
    if p.claude {
        cmd.args(["--tools", "", "--no-session-persistence"]);
    } else {
        cmd.args(["-c", "mcp_servers={}", "-c", "features.shell_tool=false"]);
    }
    configure_model(&mut cmd, cfg, p, model, &key);
    ensure!(!cancel.load(Ordering::Relaxed), "Cancelled");
    let mut proc = Process::spawn(&mut cmd)?;
    if p.claude {
        proc.write(claude_message(prompt, &[], "")?)?;
    } else {
        proc.initialize()?;
    }
    let mut answer = String::new();
    let until = Instant::now() + Duration::from_secs(75);
    loop {
        ensure!(Instant::now() < until, "Draft timed out");
        ensure!(!cancel.load(Ordering::Relaxed), "Cancelled");
        let Some(v) = proc.packet()? else { continue };
        ensure!(v["error"].is_null(), "Model request failed");
        if p.claude {
            match text(&v["type"]) {
                "assistant" => {
                    if let Some(items) = v["message"]["content"].as_array() {
                        for i in items.iter().filter(|i| i["type"] == "text") {
                            answer.push_str(text(&i["text"]));
                        }
                    }
                }
                "result" => {
                    ensure!(v["is_error"] != true, "Review model failed");
                    if !text(&v["result"]).is_empty() {
                        answer = text(&v["result"]).to_owned();
                    }
                    break;
                }
                "control_request" => bail!("Unexpected tool request"),
                _ => {}
            }
            continue;
        }
        if v["method"].is_null() {
            match v["id"].as_u64() {
                Some(1) => {
                    proc.write(json!({"method":"initialized","params":{}}))?;
                    let mut opts = json!({"cwd":temp.path(),"ephemeral":true,"sandbox":"read-only","approvalPolicy":"never"});
                    if !model.name.is_empty() {
                        opts["model"] = json!(model.name)
                    }
                    if !p.url.is_empty() {
                        opts["modelProvider"] = json!("cdesk")
                    }
                    proc.rpc("thread/start", opts, 2)?;
                }
                Some(2) => {
                    let res = &v["result"];
                    ensure!(
                        model.name.is_empty()
                            || res["model"].is_null()
                            || res["model"] == model.name,
                        "Model changed"
                    );
                    let sid = res["thread"]["id"].as_str().context("Missing thread ID")?;
                    let mut params = json!({"threadId":sid,"input":codex_input(prompt,&[])});
                    if !model.name.is_empty() {
                        params["model"] = json!(model.name)
                    }
                    if !model.effort.is_empty() {
                        params["effort"] = json!(model.effort)
                    }
                    proc.rpc("turn/start", params, 3)?;
                }
                _ => {}
            }
            continue;
        }
        ensure!(v["id"].is_null(), "Unexpected tool request");
        let item = &v["params"]["item"];
        match text(&v["method"]) {
            "item/completed" if item["type"] == "agentMessage" => {
                answer = text(&item["text"]).into()
            }
            "turn/completed" => {
                ensure!(
                    v["params"]["turn"]["status"] == "completed",
                    "Review model failed"
                );
                break;
            }
            _ => {}
        }
    }
    Ok(scrub(&answer, &key))
}
