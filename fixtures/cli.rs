//! Offline JSON protocol peer. Compiled only for the fixtures test feature.
use serde_json::{Value, json};
use std::io::{self, BufRead};
const REPORT: &str = "Checks completed.\n\n- Tests passed\n- Build blocked\n\nNEEDS_INPUT\r\nHow should I create the new repository?\r\nA) Create locally\r\nB) I will create it\r\nC) Keep the plan";
fn discussion(msg: &str) -> String {
    let pending = msg
        .split_once("Pending on snapshot #")
        .unwrap()
        .1
        .split_once("\n\n")
        .unwrap()
        .0;
    let (thread, kind, body) = if msg.contains("Review the timeout instead") {
        assert!(msg.contains("PrePR  Which retry?"));
        assert!(msg.contains("You    Review the timeout instead"));
        assert!(!pending.contains("Thread #1 "));
        (2, "answer", "The timeout is five seconds.")
    } else if msg.contains("Single retry for missing replies") {
        assert!(!pending.contains("Thread #1 "));
        assert!(pending.contains("Thread #2 "));
        (2, "clarify", "Which retry?")
    } else if pending.contains("Thread #1 ") {
        assert!(!pending.contains("Thread #2 "));
        (1, "answer", "The original key prevents duplicates.")
    } else {
        assert!(pending.contains("Thread #2 ") && pending.contains("Thread #3 "));
        (3, "answer", "One charge is recorded.")
    };
    format!(
        "CDESK_REVIEW {}",
        json!({"thread":thread,"kind":kind,"body":body})
    )
}
fn submit_text(msg: &str) -> String {
    assert!(msg.contains("+new UI"));
    assert!(msg.contains("-old UI"));
    assert!(msg.contains("caveman style"));
    assert!(!msg.contains("Private conversation"));
    json!({"changes":[{"repo":"web","part":"preserve saved carts","bullets":["Restore saved items","Test checkout retries"]}]}).to_string()
}
fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.is_empty() && std::path::Path::new("check-program-launch").is_file() {
        std::fs::rename("check-program-launch", "program-started").unwrap();
        return;
    }
    if args == ["login", "status"] || args == ["auth", "status"] {
        if std::path::Path::new("needs-sign-in").exists() {
            std::process::exit(1);
        }
        return;
    }
    if args == ["login"] || args == ["auth", "login"] {
        std::fs::rename("needs-sign-in", "signed-in").unwrap();
        return;
    }
    let send = |v: Value| println!("{v}");
    let say = |msg: &str| {
        send(
            json!({"method":"item/completed","params":{"item":{"type":"agentMessage","text":msg}}}),
        )
    };
    let finish =
        || send(json!({"method":"turn/completed","params":{"turn":{"status":"completed"}}}));
    let mut resumed = None;
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let v: Value = serde_json::from_str(&line).unwrap();
        let id = &v["id"];
        let p = &v["params"];
        if v["type"] == "control_request" {
            send(
                json!({"response":{"request_id":"catalog","response":{"models":[{"value":"claude-mock"}]}}}),
            );
            continue;
        }
        if v["type"] == "user" {
            let content = &v["message"]["content"];
            if content.is_array() {
                use base64::{Engine as _, engine::general_purpose::STANDARD};
                assert!(
                    content[0]["text"]
                        .as_str()
                        .unwrap()
                        .ends_with("  check\n\timage [Image #1]  \n")
                );
                assert_eq!(content[1]["type"], "image");
                assert!(
                    content[0]["text"]
                        .as_str()
                        .unwrap()
                        .contains(".cdesk-attachments/")
                );
                let source = &content[1]["source"];
                assert_eq!(source["type"], "base64");
                assert_eq!(source["media_type"], "image/png");
                assert!(
                    STANDARD
                        .decode(source["data"].as_str().unwrap())
                        .unwrap()
                        .starts_with(b"\x89PNG")
                );
            }
            send(
                json!({"type":"system","subtype":"init","session_id":"claude-test","model":"claude-mock"}),
            );
            let response = match content.as_str() {
                Some(msg) if msg.ends_with("weekly quota") => {
                    for (kind, used) in [
                        ("seven_day", 0.37),
                        ("seven_day_sonnet", 0.73),
                        ("five_hour", 0.09),
                    ] {
                        send(
                            json!({"type":"rate_limit_event","rate_limit_info":{"rateLimitType":kind,"utilization":used}}),
                        );
                    }
                    "Weekly sample".into()
                }
                Some(msg) if msg.ends_with("lose connection") => {
                    assert!(
                        !args.contains(&"--resume".into()),
                        "replayed original request"
                    );
                    send(json!({"type":"system","subtype":"api_retry","error":"connection_error"}));
                    send(
                        json!({"type":"result","is_error":true,"result":"Connection error: ECONNRESET","modelUsage":{"claude-mock":{"contextWindow":200000}}}),
                    );
                    continue;
                }
                Some(msg) if msg.contains("Resume the previous request") => {
                    assert!(args.windows(2).any(|a| a == ["--resume", "claude-test"]));
                    "Reconnected to Claude".into()
                }
                Some(msg) if msg.starts_with("Write a ") => {
                    assert!(args.contains(&"--no-session-persistence".into()));
                    assert!(args.contains(&"--tools".into()));
                    submit_text(msg)
                }
                Some(msg) if msg.ends_with("report-question") => REPORT.into(),
                Some(msg) if msg.contains("Complete only this operation") => {
                    assert!(args.contains(&"--disallowedTools".to_owned()));
                    assert!(msg.contains("inspect docs"));
                    assert!(args.windows(2).any(|p| p == ["--model", "claude-mock"]));
                    "Docs checked".into()
                }
                Some(msg) if msg.contains("Pending on snapshot #") => discussion(msg),
                _ if content.is_array() => "Claude verified image".into(),
                _ => "Claude mock answer".into(),
            };
            let mut blocks = vec![json!({"type":"thinking","thinking":"ignore this"})];
            if response == "Docs checked" {
                blocks.push(json!({"type":"text","text":"## Summary\nDocs checked"}));
                blocks.push(json!({"type":"text","text":"## Full report\nChecked every example."}));
            } else {
                blocks.push(json!({"type":"text","text":response}));
            }
            send(
                json!({"type":"assistant","message":{"usage":{"input_tokens":50,"cache_creation_input_tokens":10,"cache_read_input_tokens":30,"output_tokens":8},"content":blocks}}),
            );
            send(
                json!({"type":"result","usage":{"input_tokens":145,"output_tokens":8},"modelUsage":{"claude-mock":{"contextWindow":200000},"other":{"contextWindow":10000}}}),
            );
            continue;
        }
        if id == "permission" {
            assert_eq!(v["result"]["decision"], "decline");
            say("Denied command");
            finish();
            continue;
        }
        match v["method"].as_str().unwrap_or_default() {
            "initialize" => {
                let home = std::path::PathBuf::from(std::env::var_os("CODEX_HOME").unwrap());
                assert!(home.join("sessions").is_dir());
                assert!(home.join("auth.json").symlink_metadata().is_err());
                assert!(std::env::var_os("CODEX_THREAD_ID").is_none());
                assert!(std::env::var_os("CODEX_SESSION_ID").is_none());
                send(json!({"id":id,"result":{}}))
            }
            "config/read" => send(
                json!({"id":id,"result":{"config":{"model":"mock","model_reasoning_effort":"high"}}}),
            ),
            "model/list" => send(
                json!({"id":id,"result":{"data":[{"model":"mock","isDefault":true,"defaultReasoningEffort":"high","supportedReasoningEfforts":[{"reasoningEffort":"high"}]}]}}),
            ),
            "thread/start" | "thread/resume" => {
                if p["ephemeral"] == true {
                    assert_eq!(p["sandbox"], "read-only");
                    assert_eq!(p["approvalPolicy"], "never");
                } else {
                    assert_eq!(p["sandbox"], "workspace-write");
                    assert_eq!(p["approvalPolicy"], "on-request");
                }
                // The role fixtures honor their configured model. Other requests
                // simulate a provider substituting its own default.
                let model = p["model"]
                    .as_str()
                    .filter(|name| name.ends_with("-model"))
                    .unwrap_or("mock");
                resumed = (v["method"] == "thread/resume")
                    .then(|| p["threadId"].as_str().unwrap().to_owned());
                let thread = if model == "continuity-model" {
                    "review-session"
                } else {
                    "lead-session"
                };
                send(
                    json!({"id":id,"result":{"thread":{"id":thread},"model":model,"reasoningEffort":"high"}}),
                )
            }
            "turn/start" => {
                let msg = p["input"][0]["text"].as_str().unwrap();
                if msg.ends_with("reject before start")
                    && !std::path::Path::new("rejected").exists()
                {
                    std::fs::write("rejected", "").unwrap();
                    send(
                        json!({"id":id,"error":{"message":"error sending request: DNS lookup failed"}}),
                    );
                    continue;
                }
                send(json!({"id":id,"result":{"turn":{"id":"active-turn"}}}));
                send(
                    json!({"method":"item/completed","params":{"item":{"type":"reasoning","text":"ignore this"}}}),
                );
                send(
                    json!({"method":"thread/tokenUsage/updated","params":{"threadId":"lead-session","tokenUsage":{"total":{"totalTokens":1100},"last":{"totalTokens":800},"modelContextWindow":128000}}}),
                );
                send(
                    json!({"method":"thread/tokenUsage/updated","params":{"threadId":"lead-session","tokenUsage":{"total":{"totalTokens":1200},"last":{"totalTokens":320},"modelContextWindow":128000}}}),
                );
                send(
                    json!({"method":"thread/tokenUsage/updated","params":{"threadId":"different-thread","tokenUsage":{"total":{"totalTokens":9000},"last":{"totalTokens":5600},"modelContextWindow":32000}}}),
                );
                if msg.ends_with("weekly quota") {
                    send(
                        json!({"method":"account/rateLimits/updated","params":{"rateLimits":{"limitId":"codex","primary":{"usedPercent":7,"windowDurationMins":300},"secondary":{"usedPercent":42,"windowDurationMins":10080}}}}),
                    );
                    say("Weekly sample");
                    finish();
                } else if msg.ends_with("reject before start") {
                    assert!(
                        resumed.is_none(),
                        "tried to resume a thread that never started"
                    );
                    say("Original prompt received");
                    finish();
                } else if msg.ends_with("native retry") {
                    send(
                        json!({"method":"error","params":{"threadId":"lead-session","willRetry":true,"error":{"message":"Reconnecting... 1/5","additionalDetails":"stream disconnected before completion"}}}),
                    );
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    say("Provider recovered");
                    finish();
                } else if msg.ends_with("lose connection") || msg.ends_with("drop during tool") {
                    assert!(resumed.is_none(), "replayed original request");
                    say("Saved partial progress");
                    if msg.ends_with("drop during tool") {
                        send(
                            json!({"method":"item/started","params":{"item":{"type":"commandExecution","id":"busy"}}}),
                        );
                    }
                    send(
                        json!({"method":"turn/completed","params":{"turn":{"status":"failed","error":{"message":"stream disconnected before completion"}}}}),
                    );
                } else if msg.contains("Resume the previous request") {
                    assert_eq!(resumed.as_deref(), Some("lead-session"));
                    assert_eq!(p["input"].as_array().unwrap().len(), 1);
                    assert!(msg.contains("Never repeat"));
                    if !std::path::Path::new("wait-for-steer").exists() {
                        say("Reconnected to Codex");
                        finish();
                    }
                } else if msg.ends_with("invalid auth") {
                    send(
                        json!({"method":"turn/completed","params":{"turn":{"status":"failed","error":{"message":"authentication failed while sending request"}}}}),
                    );
                } else if msg.starts_with("Write a ") {
                    assert_eq!(p["model"], "mock");
                    assert_eq!(p["effort"], "high");
                    say(&submit_text(msg));
                    finish();
                } else if msg.contains("Pending on snapshot #") {
                    say(
                        "CDESK_REVIEW {\"thread\":1,\"kind\":\"fixed\",\"body\":\"intermediate only\"}",
                    );
                    say(&discussion(msg));
                    finish();
                } else if msg.ends_with("  check\n\timage [Image #1]  \n") {
                    assert!(msg.contains(".cdesk-attachments/"));
                    verify_image(&p["input"][1]);
                    say("Codex verified image");
                    finish();
                } else if msg.ends_with("observe the serial port") {
                    assert_eq!(p["model"], "monitor-model");
                    assert!(msg.contains("You are the monitoring subtask"));
                    send(
                        json!({"method":"item/started","params":{"item":{"type":"commandExecution","id":"17","command":"echo CDESK_STATUS"}}}),
                    );
                    for s in [
                        "secret line\nCDESK_STA",
                        "TUS Starting VM\nCDESK_STATUS Booted\nCDESK_STATUS Ready",
                    ] {
                        send(
                            json!({"method":"item/commandExecution/outputDelta","params":{"itemId":"17","delta":s}}),
                        );
                    }
                    send(
                        json!({"method":"item/completed","params":{"item":{"type":"commandExecution","id":"17","exitCode":0}}}),
                    );
                } else if msg.ends_with("monitor") {
                    send(
                        json!({"method":"item/started","params":{"item":{"type":"commandExecution","id":"1","command":"echo CDESK_STATUS"}}}),
                    );
                    for s in ["private output\nCDESK_", "STATUS p95 32ms\n"] {
                        send(
                            json!({"method":"item/commandExecution/outputDelta","params":{"itemId":"1","delta":s}}),
                        )
                    }
                } else if msg.contains(r#""goal":"test native question""#) {
                    say("Tests found two targets.");
                    send(
                        json!({"method":"item/tool/requestUserInput","id":"question","params":{"questions":[
                            {"id":"env","question":"Which environment?","options":[{"label":"Staging"},{"label":"Local"}]},
                            {"id":"mode","question":"Which mode?","options":[{"label":"Quick"},{"label":"Complete"}]}
                        ]}}),
                    );
                } else if msg.ends_with("watch failing service") {
                    say("Heartbeat missing for five minutes.");
                    send(
                        json!({"method":"turn/completed","params":{"turn":{"status":"failed","error":{"message":"Service log inaccessible"}}}}),
                    );
                } else if msg.ends_with("approval")
                    || msg.contains(r#""goal":"test command consent""#)
                {
                    send(
                        json!({"method":"item/commandExecution/requestApproval","id":"permission","params":{"command":"fixture example"}}),
                    );
                } else {
                    if msg.ends_with("report-question") {
                        say(REPORT)
                    } else if msg.ends_with("check-context") {
                        assert!(!msg.contains("PRIVATE"));
                        if msg.contains("SHARED-SECOND") {
                            assert!(!msg.contains("SHARED-FIRST") && !msg.contains("TEST-GOAL"));
                            say("Delta received")
                        } else if msg.contains("SHARED-FIRST") {
                            assert!(msg.contains("TEST-GOAL"));
                            say("Initial context received")
                        } else {
                            assert!(!msg.contains("Task context") && !msg.contains("TEST-GOAL"));
                            say("No update")
                        }
                    } else if msg.ends_with("Evaluation") {
                        assert_eq!(p["model"], "mock");
                        assert_eq!(p["effort"], "high");
                        say(
                            "NEEDS_INPUT\nWhat would you like me to evaluate, and which repository or feature should I focus on?\n\n- Code quality and architecture\n- Bugs and correctness\n- Test coverage and performance\n- Overall project assessment",
                        )
                    } else if msg.ends_with("direct-check") {
                        assert_eq!(p["model"], "mock");
                        assert_eq!(p["effort"], "high");
                        assert!(msg.contains("Do not delegate."));
                        assert!(!msg.contains("CDESK_SPECIALIST"));
                        say("Direct model completed")
                    } else if msg.ends_with("detailed-handoff") {
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Test","name":"Evidence","goal":"inspect detailed evidence"}"#,
                        )
                    } else if msg.ends_with("watch-handoff") {
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Monitor","name":"Evidence","goal":"observe detailed evidence","wait":true}"#,
                        )
                    } else if msg.ends_with("observe detailed evidence")
                        || msg.contains(r#""goal":"inspect detailed evidence""#)
                    {
                        assert!(msg.contains("## Full report") && msg.contains("## Summary"));
                        say(&format!(
                            "## Summary\nThe last check failed. Hold release.\n\n## Full report\n\n{}\nFINAL EVIDENCE",
                            "Device measurements.\n".repeat(180)
                        ))
                    } else if msg.contains("The last check failed. Hold release.") {
                        assert!(
                            msg.contains("Verify these helper results")
                                || msg.contains("Your monitor finished.")
                        );
                        assert!(
                            !msg.contains("Device measurements.")
                                && !msg.contains("FINAL EVIDENCE")
                        );
                        let link = msg
                            .split_once("[Full report](")
                            .unwrap()
                            .1
                            .split_once(')')
                            .unwrap()
                            .0;
                        assert!(link.starts_with(".cdesk-reports/Evidence-"));
                        let full = std::fs::read_to_string(link).unwrap();
                        assert!(full.len() > 2400 && full.ends_with("FINAL EVIDENCE"));
                        say("Lead read the final evidence")
                    } else if msg.ends_with("parallel-watches") {
                        say(
                            r#"CDESK_SPECIALIST [{"operation":"Monitor","name":"Boot","goal":"observe the serial port","wait":true},{"operation":"Monitor","name":"Logs","goal":"watch undecided service"}]"#,
                        )
                    } else if msg.ends_with("background-question") {
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Monitor","name":"Logs","goal":"watch undecided service","wait":false}"#,
                        )
                    } else if msg.ends_with("background-failure") {
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Monitor","name":"Logs","goal":"watch failing service","wait":true}"#,
                        )
                    } else if msg.ends_with("background-consent") {
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Monitor","name":"Logs","goal":"check approval","wait":true}"#,
                        )
                    } else if msg.ends_with("watch undecided service") {
                        assert!(msg.contains("You were assigned by the lead"));
                        say("No service selected.\nNEEDS_INPUT\nWhich service?\nA) API\nB) Web")
                    } else if msg.contains("Your monitor finished.") && msg.contains("Blocked.") {
                        assert!(
                            msg.contains("Resolve subtask blockers")
                                && !msg.contains("CDESK_SPECIALIST")
                        );
                        assert_eq!(p["model"], "lead-model");
                        if msg.contains("Service log inaccessible") {
                            assert!(msg.contains("Heartbeat missing for five minutes."));
                            say("Lead received service error")
                        } else {
                            assert!(msg.contains("No service selected.") && msg.contains("B) Web"));
                            say("Lead chose the API")
                        }
                    } else if msg.ends_with("boot-and-verify") {
                        assert!(msg.contains("ALWAYS assign monitoring"));
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Monitor","name":"Boot","goal":"observe the serial port","wait":true}"#,
                        )
                    } else if msg.contains("Your monitor finished.") {
                        assert!(msg.contains("Boot  Steering accepted"));
                        assert!(!msg.contains("CDESK_SPECIALIST"));
                        assert_eq!(p["model"], "lead-model");
                        say("Boot verified")
                    } else if msg.ends_with("review shared photo") {
                        assert_eq!(p["model"], "lead-model");
                        verify_shared_photo(msg, &p["input"]);
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Review","name":"Photo","goal":"check local picture"}"#,
                        )
                    } else if msg.ends_with("review-retry-flow") {
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Review","name":"Audit","goal":"inspect checkout retries"}"#,
                        )
                    } else if msg.contains("Verify these helper results")
                        && msg.contains("First audit ready")
                    {
                        assert!(msg.contains(
                            r#"["Audit","Review","available","inspect checkout retries"]"#
                        ));
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Review","name":"Verify","goal":"recheck retry logic"}"#,
                        )
                    } else if msg.ends_with("separate-opinion") {
                        assert!(
                            msg.contains(r#"["Audit","Review","available","recheck retry logic"]"#)
                        );
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Review","name":"Safety","goal":"check access controls","fresh":true}"#,
                        )
                    } else if msg.ends_with("pick-earlier-reviewer") {
                        assert!(
                            msg.contains(r#"["Audit","Review","available","recheck retry logic"]"#)
                        );
                        assert!(msg.contains(
                            r#"["Safety","Review","available","check access controls"]"#
                        ));
                        assert!(!msg.contains("PRIVATE"));
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Review","name":"Safety","reuse":"Audit","goal":"confirm retry fix"}"#,
                        )
                    } else if msg.ends_with("crew-request") {
                        assert!(msg.contains("Proactively delegate"));
                        say(
                            r#"CDESK_SPECIALIST [{"operation":"Test","goal":"verify changes","name":"Probe","model":"bypass"},{"operation":"Fix","goal":"fix parser","name":"Probe"},{"operation":"Review","name":"two words","goal":"inspect changes"},{"operation":"Plan","name":"Extra","goal":"over budget"}]"#,
                        )
                    } else if msg.ends_with("cross-provider") {
                        assert!(args.contains(&"features.multi_agent=false".to_owned()));
                        say(
                            r#"CDESK_SPECIALIST [{"operation":"Plan","name":"Docs","goal":"inspect docs"},{"operation":"Test","name":"Checks","goal":"run unit suite"}]"#,
                        )
                    } else if msg.ends_with("native-question") {
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Test","name":"Scope","goal":"test native question"}"#,
                        )
                    } else if msg.ends_with("command-consent") {
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Test","name":"Scope","goal":"test command consent"}"#,
                        )
                    } else if msg.ends_with("child-question") {
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Test","name":"Scope","goal":"pick coverage"}"#,
                        )
                    } else if msg.ends_with("nested-request") {
                        say(
                            r#"CDESK_SPECIALIST {"operation":"Plan","name":"Sketch","goal":"try nesting"}"#,
                        )
                    } else if msg.ends_with("delegate") {
                        say("CDESK_SPECIALIST {\"operation\":\"Test\",\"goal\":\"check code\"}")
                    } else if msg.contains("Complete only this operation") {
                        assert!(!msg.contains("Proactively delegate"));
                        if p["model"] == "continuity-model" {
                            assert!(!msg.contains("Existing subtasks ["));
                            if msg.contains(r#""goal":"inspect checkout retries""#) {
                                assert!(resumed.is_none());
                                say("First audit ready")
                            } else if msg.contains(r#""goal":"check access controls""#) {
                                assert!(resumed.is_none());
                                say("Independent opinion")
                            } else {
                                assert_eq!(resumed.as_deref(), Some("review-session"));
                                assert!(msg.contains(r#""name":"Audit""#));
                                say("Resumed audit")
                            }
                        } else if msg.contains("pick coverage") {
                            assert!(msg.contains("You were assigned by the lead"));
                            say("Found a unit suite.\nNEEDS_INPUT\nWhich suite?\nA) Unit\nB) Full")
                        } else if msg.contains("try nesting") {
                            say(r#"CDESK_SPECIALIST {"operation":"Test","goal":"forbidden"}"#)
                        } else if msg.contains("verify changes") {
                            assert_eq!(p["model"], "test-model");
                            assert_eq!(p["effort"], "low");
                            say("Tests passed")
                        } else if msg.contains("fix parser") {
                            assert_eq!(p["model"], "fix-model");
                            say("Parsing fixed")
                        } else if msg.contains("check local picture") {
                            assert_eq!(p["model"], "review-model");
                            verify_shared_photo(msg, &p["input"]);
                            say("Read shared photo")
                        } else if msg.contains("inspect changes") {
                            assert_eq!(p["model"], "review-model");
                            say("Review complete")
                        } else {
                            say("Specialist passed")
                        }
                    } else if msg.contains("Verify these helper results")
                        && msg.contains("Which suite?")
                    {
                        assert_eq!(p["model"], "lead-model");
                        assert!(
                            msg.contains("Resolve subtask blockers") && msg.contains("Blocked")
                        );
                        assert!(
                            msg.contains("Found a unit suite.")
                                && msg.contains("A) Unit")
                                && msg.contains("B) Full")
                        );
                        say("Lead selected unit tests from the plan")
                    } else if msg.contains("Verify these helper results")
                        && msg.contains("Which environment?")
                    {
                        assert_eq!(p["model"], "lead-model");
                        assert!(
                            msg.contains("Tests found two targets.") && msg.contains("Staging")
                        );
                        assert!(msg.contains("Which mode?") && msg.contains("Complete"));
                        say(
                            "I can infer the mode.\nNEEDS_INPUT\nWhere should I run the tests?\nA) Staging\nB) Local",
                        )
                    } else if msg.contains("Verify these helper results")
                        && msg.contains("Docs checked")
                    {
                        assert!(msg.contains("[Full report]("));
                        assert!(!msg.contains("Checked every example."));
                        assert!(msg.contains("Specialist passed"));
                        assert!(msg.ends_with("Only docs now"));
                        say("Checked both reports and steering")
                    } else if msg.contains("Verify these helper results")
                        && msg.contains("Tests passed")
                    {
                        assert_eq!(p["model"], "lead-model");
                        assert!(msg.contains("Parsing fixed") && msg.contains("Review complete"));
                        assert!(!msg.contains("over budget"));
                        say("Lead verified crew")
                    } else {
                        say("Lead completed")
                    }
                    finish();
                }
            }
            "turn/steer" => {
                assert_eq!(p["expectedTurnId"], "active-turn");
                if p["input"][0]["text"] != "steer" {
                    let text = p["input"][0]["text"].as_str().unwrap();
                    assert!(text.ends_with("  check\n\timage [Image #1]  \n"));
                    assert!(text.contains(".cdesk-attachments/"));
                    verify_image(&p["input"][1]);
                }
                send(json!({"id":id,"result":{}}));
                say("Steering accepted");
                finish();
            }
            _ => {}
        }
    }
}

fn verify_image(image: &Value) {
    assert_eq!(image["type"], "localImage");
    let data = std::fs::read(image["path"].as_str().unwrap()).unwrap();
    assert!(data.starts_with(b"\x89PNG"));
}

fn verify_shared_photo(prompt: &str, input: &Value) {
    assert!(prompt.contains(".cdesk-attachments/"));
    assert_eq!(input.as_array().unwrap().len(), 1, "no native image replay");
    let mut files = std::fs::read_dir(".cdesk-attachments").unwrap();
    let path = files.next().unwrap().unwrap().path();
    assert_eq!(
        std::fs::read(path).unwrap(),
        b"\x89PNG\r\n\x1a\nfixture photo"
    );
    assert!(files.next().is_none());
}
