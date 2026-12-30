use super::*;
use crate::agents::providers::codex::{for_turn, TRANSPORT};

fn fixture(mode: &str, session: &str, speed: &str) -> TurnIn {
    TurnIn {
        thread: "fixture".into(),
        gen: "codex-rpc-fixture".into(),
        codex_home: "/synthetic/account".into(),
        cwd: "/synthetic".into(),
        session: session.into(),
        speed: speed.into(),
        speed_args: vec!["-c".into(), "service_tier=\"fast\"".into()],
        mcp_url: "http://127.0.0.1:43333/mcp?k=fixture-only".into(),
        effort: "high".into(),
        runtime: "approval-required".into(),
        prompt: "Synthetic instructions".into(),
        text: "Synthetic message".into(),
        settings: vec![(TRANSPORT.into(), mode.into())],
        ..Default::default()
    }
}

fn choose(a: &TurnIn) -> Box<dyn Driver> {
    for_turn("codex", a, Box::new(CodexDriver::new()))
}

fn sent(r: &Reaction) -> Value {
    serde_json::from_str(r.send.last().unwrap()).unwrap()
}
fn init(d: &mut dyn Driver) -> Reaction {
    d.on_line(&json!({"id":1,"result":{"userAgent":"backplane/0.180.0 (Linux)"}}))
}
fn open(d: &mut dyn Driver, id: &str, status: &str) -> Reaction {
    d.on_line(&json!({"id":2,"result":{"thread":{"id":id,"status":{"type":status}},
        "cwd":"/synthetic","approvalPolicy":"on-request","sandbox":{"type":"readOnly","networkAccess":false}}}))
}
fn active() -> Box<dyn Driver> {
    let a = fixture("app-server", "t", "fast");
    let mut d = choose(&a);
    d.prepare(&a).unwrap();
    d.start(&a);
    init(&mut *d);
    open(&mut *d, "t", "idle");
    d.on_line(&json!({"id":3,"result":{"turn":{"id":"x"}}}));
    d
}

#[test]
fn codex_transport_is_opt_in() {
    for mode in ["", "cli", "other"] {
        let a = fixture(mode, "", "");
        let d = choose(&a);
        assert_eq!(d.argv(&a)[0], "exec");
        assert!(d.closes_stdin());
    }
    let a = fixture("app-server", "", "");
    assert_eq!(
        for_turn("pi", &a, Box::new(CodexDriver::new())).argv(&a)[0],
        "exec"
    );
}

#[test]
fn fresh_and_resume_keep_speed_out_of_profile_and_secrets_out_of_rpc() {
    for session in ["", "t"] {
        for (speed, expected) in [("", "default"), ("fast", "priority"), ("ultrafast", "ultrafast")] {
            let mut a = fixture("app-server", session, speed);
            a.images.push("/synthetic/a.png".into());
            a.mcp.codex_args = vec!["-c".into(), "mcp_servers.other.args=[\"hello\"]".into()];
            let mut d = choose(&a);
            d.prepare(&a).unwrap();
            assert_eq!(d.argv(&a), ["app-server", "--listen", "stdio://"]);
            assert!(!d.closes_stdin());
            assert!(!d.ends_on_turn_end());
            assert_eq!(d.env(&a), CodexDriver::new().env(&a));
            a.text = "context authorized after prepare".into();
            assert_eq!(d.start(&a).len(), 1);
            let r = init(&mut *d);
            assert_eq!(r.send.len(), 2);
            assert!(!r.send.join("").contains("fixture-only"));
            let req = sent(&r);
            assert_eq!(
                req["method"],
                if session.is_empty() {
                    "thread/start"
                } else {
                    "thread/resume"
                }
            );
            let p = &req["params"];
            assert_eq!(p["sandbox"], "read-only");
            assert_eq!(p["approvalPolicy"], "on-request");
            assert_eq!(p["config"]["features"]["apps"], false);
            assert_eq!(p["config"]["mcp_servers"]["other"]["args"][0], "hello");
            assert_eq!(p["config"]["developer_instructions"], a.prompt);
            assert!(p["config"].get("service_tier").is_none());
            let r = open(&mut *d, "t", "idle");
            let turn = sent(&r);
            let p = &turn["params"];
            assert_eq!(turn["method"], "turn/start");
            assert_eq!(p["serviceTierForTurn"], expected);
            assert_eq!(p["effort"], "high");
            assert_eq!(p["input"][0]["type"], "localImage");
            assert_eq!(p["input"][1]["text"], a.text);
            assert!(open(&mut *d, "t", "idle").send.is_empty());
        }
    }
}

#[test]
fn unsupported_busy_or_mismatched_never_sends_prompt() {
    let a = fixture("app-server", "t", "");
    for (id, status) in [("different", "idle"), ("t", "active"), ("t", "systemError")] {
        let mut d = choose(&a);
        d.prepare(&a).unwrap();
        d.start(&a);
        init(&mut *d);
        let r = open(&mut *d, id, status);
        assert!(r.send.is_empty());
        assert_eq!(r.shapes[0]["type"], "turn.failed");
        assert!(open(&mut *d, "t", "idle").send.is_empty());
    }
    let mut d = choose(&a);
    d.prepare(&a).unwrap();
    d.start(&a);
    let r = d.on_line(&json!({"id":1,"result":{"userAgent":"backplane/0.167.0"}}));
    assert!(r.send.is_empty());
    assert_eq!(r.shapes[0]["type"], "turn.failed");
}

#[test]
fn warm_start_binds_new_input_effort_speed_and_rejects_stale_replies() {
    let mut a = fixture("app-server", "t", "fast");
    a.gen = "codex-rpc-next".into();
    let mut driver = choose(&a);
    driver.prepare(&a).unwrap();
    a.text = "second question".into();
    driver.start(&a);
    let line: Value = serde_json::from_str(&driver.warm_request().unwrap()).unwrap();
    assert_eq!(line["method"], "turn/start");
    assert_eq!(line["params"]["threadId"], "t");
    assert_eq!(line["params"]["input"][0]["text"], "second question");
    assert_eq!(line["params"]["effort"], "high");
    assert_eq!(line["params"]["serviceTierForTurn"], "priority");
    assert!(driver.warm_request().is_none());
    assert!(driver.on_line(&json!({"id":3,"result":{"turn":{"id":"old"}}})).shapes.is_empty());
    let ack = driver.on_line(&json!({"id":line["id"],"result":{"turn":{"id":"new"}}}));
    assert_eq!(ack.shapes[0]["thread_id"], "t");
    let end = |id: &str| json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":id,"status":"completed"}}});
    assert!(driver.on_line(&end("old")).shapes.is_empty());
    assert!(driver.warm_session().is_none());
    assert_eq!(driver.on_line(&end("new")).shapes[0]["type"], "turn.completed");
    assert_eq!(driver.warm_session(), Some("t"));
}

#[test]
fn warm_slots_are_bounded_and_tool_or_uncertain_turns_are_discarded() {
    let end = json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"x","status":"completed"}}});
    let mut children: Vec<_> = (0..3).map(|_| {
        let mut child = active();
        child.on_line(&end);
        child
    }).collect();
    assert!(children[0].park_codex());
    assert!(children[1].park_codex());
    assert!(!children[2].park_codex());
    children.remove(0);
    assert!(children[1].park_codex());
    drop(children);
    for kind in ["commandExecution","fileChange","mcpToolCall","unrecognized"] {
        let mut child = active();
        child.on_line(&json!({"method":"item/started","params":{"threadId":"t","turnId":"x","item":{"type":kind}}}));
        child.on_line(&end);
        assert!(!child.park_codex());
    }
    let mut child = active();
    steer_request(&mut *child);
    child.on_line(&end);
    assert!(!child.park_codex());
}

#[test]
fn events_are_scoped_and_final_only_once() {
    let mut d = active();
    let event = |method: &str, mut p: Value| {
        p["threadId"] = json!("t");
        p["turnId"] = json!("x");
        json!({"method":method,"params":p})
    };
    let delta = event("item/agentMessage/delta", json!({"delta":"hello"}));
    assert_eq!(d.on_line(&delta).shapes[0]["text"], "hello");
    let msg = event(
        "item/completed",
        json!({"item":{"type":"agentMessage","text":"done","id":"a"}}),
    );
    assert_eq!(d.on_line(&msg).shapes[0]["item"]["type"], "agent_message");
    let usage = event(
        "thread/tokenUsage/updated",
        json!({"tokenUsage":{"total":{"inputTokens":8,"outputTokens":4},"last":{"totalTokens":6}}}),
    );
    assert_eq!(d.on_line(&usage).shapes[0]["used"], 6);
    let mut end = event(
        "turn/completed",
        json!({"turn":{"id":"wrong","status":"completed"}}),
    );
    assert!(d.on_line(&end).shapes.is_empty());
    end["params"]["turn"]["id"] = json!("x");
    let r = d.on_line(&end);
    assert_eq!(r.shapes[0]["usage"]["output_tokens"], 4);
    assert!(d.closes_stdin());
    assert!(d.on_line(&end).shapes.is_empty());
    assert!(d.on_line(&msg).shapes.is_empty());
}

#[test]
fn approval_interrupt_and_late_replies() {
    let mut d = active();
    let mut req = json!({"id":"q","method":"item/commandExecution/requestApproval",
        "params":{"threadId":"t","turnId":"other","command":"pwd"}});
    assert!(sent(&d.on_line(&req))["error"].is_object());
    req["params"]["turnId"] = json!("x");
    assert_eq!(d.on_line(&req).shapes[0]["type"], "bp.ask");
    for (answer, want) in [("deny", "decline"), ("accept", "accept")] {
        let r: Value = serde_json::from_str(&d.answer(&req, answer)[0]).unwrap();
        assert_eq!(r["result"]["decision"], want);
    }
    let stop: Value = serde_json::from_str(&d.on_stop()[0]).unwrap();
    assert_eq!(stop["method"], "turn/interrupt");
    assert_eq!(stop["params"]["turnId"], "x");
    assert!(d.answer(&req, "accept").is_empty());
}

use super::super::isolation::{Launch, Sessions};

fn launch(env: &[(String, String)]) -> Launch<'_> {
    Launch {
        account: Some(("first", 1)),
        program: std::path::Path::new("codex"),
        account_args: &[],
        project: "project",
        root: "/synthetic",
        env,
        sandbox: None,
        grants: &[],
        approvals: &[],
    }
}

fn started(id: &str) -> Value {
    json!({"type":"thread.started","thread_id":id})
}

fn completed() -> Value {
    json!({"type":"turn.completed"})
}

fn previous_turn(a: &mut TurnIn) -> Sessions {
    let mut sessions = Sessions::default();
    let env = choose(a).env(a);
    assert!(!sessions.begin(a, launch(&env)));
    sessions.observe(&started("t"));
    sessions.observe(&completed());
    a.session = "t".into();
    sessions
}

#[test]
fn resolved_boundaries_replace_resume_before_rpc() {
    for case in [
        "login",
        "sign-in",
        "unmanaged",
        "program",
        "account args",
        "codex home",
        "hub thread",
        "project",
        "root",
        "cwd",
        "model",
        "instructions",
        "runtime",
        "interaction",
        "os sandbox",
        "sandbox env",
        "grants",
        "mcp ids",
        "mcp config",
        "mcp args",
        "mcp credential",
        "parts",
        "endpoint",
        "other session",
    ] {
        let mut a = fixture("app-server", "", "fast");
        let mut sessions = previous_turn(&mut a);
        let args = vec!["different".to_owned()];
        let extra = vec![("MODE".into(), "changed".into())];
        let mut scope = launch(&[]);
        match case {
            "login" => scope.account = Some(("second", 1)),
            "sign-in" => scope.account = Some(("first", 2)),
            "unmanaged" => scope.account = None,
            "program" => scope.program = std::path::Path::new("other"),
            "account args" => scope.account_args = &args,
            "codex home" => a.codex_home.push_str("/other"),
            "hub thread" => a.thread.push('2'),
            "project" => scope.project = "other",
            "root" => scope.root = "/other",
            "cwd" => a.cwd.push_str("/sub"),
            "model" => a.model = "other".into(),
            "instructions" => a.prompt.push_str(" revised"),
            "runtime" => a.runtime = "auto".into(),
            "interaction" => a.interaction = "supervised".into(),
            "os sandbox" => scope.sandbox = Some((&args, &[])),
            "sandbox env" => scope.sandbox = Some((&[], &extra)),
            "grants" => scope.grants = &args,
            "mcp ids" => a.mcp.ids.push("extra".into()),
            "mcp config" => a.mcp.fingerprint = "revised".into(),
            "mcp args" => a.mcp.codex_args = vec!["-c".into(), "mcp_servers.other.args=[]".into()],
            "mcp credential" => a.mcp.codex_env.push(("MOCK_HEADER".into(), "replacement".into())),
            "parts" => a.pcbparts_url = "http://127.0.0.1:43333/parts?k=fixture-only".into(),
            "endpoint" => a.mcp_url.push_str("-changed"),
            "other session" => a.session = "other".into(),
            _ => unreachable!(),
        }
        let mut d = choose(&a);
        d.prepare(&a).unwrap();
        let env = d.env(&a);
        scope.env = &env;
        assert!(sessions.begin(&mut a, scope), "{case}");
        assert!(a.session.is_empty());
        d.start(&a);
        let rpc = sent(&init(&mut *d));
        assert_eq!(rpc["method"], "thread/start", "{case}");
        assert!(rpc["params"].get("threadId").is_none());
        if case == "instructions" {
            assert_eq!(rpc["params"]["config"]["developer_instructions"], a.prompt);
            let stale = open(&mut *d, "t", "idle");
            assert!(stale.send.is_empty());
            assert_eq!(stale.shapes[0]["type"], "turn.failed");
        }
    }
}

#[test]
fn only_rotating_local_generation_and_turn_inputs_preserve_continuity() {
    fn rotate(a: &mut TurnIn, gen: &str, key: &str) {
        a.gen = gen.into();
        let url = format!("http://127.0.0.1:43333/mcp/fixture.{gen}");
        a.mcp_url = format!("{url}?k={key}");
        a.pcbparts_url = format!("{url}/parts?k={key}");
        a.mcp.codex_env = vec![(crate::mcpx::gen::CODEX_URL_VAR.into(), a.mcp_url.clone())];
    }
    for extra in ["", "&grant=extra"] {
        let mut a = fixture("app-server", "", "fast");
        rotate(&mut a, "1", &"a".repeat(64));
        let mut sessions = previous_turn(&mut a);
        rotate(&mut a, "2", &format!("{}{extra}", "b".repeat(64)));
        a.speed = "ultrafast".into();
        a.text = "follow-up".into();
        a.effort = "medium".into();
        let mut d = choose(&a);
        d.prepare(&a).unwrap();
        let env = d.env(&a);
        assert_eq!(sessions.begin(&mut a, launch(&env)), !extra.is_empty());
        d.start(&a);
        let request = sent(&init(&mut *d));
        if extra.is_empty() {
            assert_eq!(request["method"], "thread/resume");
            assert_eq!(request["params"]["threadId"], "t");
            assert!(!request.to_string().contains(&"a".repeat(64)));
        } else {
            assert_eq!(request["method"], "thread/start");
        }
    }
}

#[test]
fn approval_expiry_revocation_and_recall_are_isolated() {
    use super::super::isolation::{applicable, generation, RPC_GEN};
    use crate::present::bot_tasks::{ApprovalScopeKind, PersonalApprovalGrant};
    assert_eq!(generation("1".into(), false), "1");
    assert!(generation("1".into(), true).starts_with(RPC_GEN));
    for scope in [ApprovalScopeKind::UntilTime, ApprovalScopeKind::ThisProject] {
        let mut list = vec![PersonalApprovalGrant {
            id: "mock".into(),
            thread: "fixture".into(),
            tool: "inspect".into(),
            scope,
            project: Some("project".into()),
            created_at_ms: 1,
            expires_at_ms: Some(10),
            revoked: false,
            revoked_at_ms: None,
        }];
        assert!(applicable(&list, "elsewhere", "other", 9).is_empty());
        let mut sessions = Sessions::default();
        let mut a = fixture("app-server", "", "");
        let env = choose(&a).env(&a);
        let before = applicable(&list, "fixture", "project", 9);
        assert_eq!(before.len(), 1);
        sessions.begin(
            &mut a,
            Launch {
                approvals: &before,
                ..launch(&env)
            },
        );
        sessions.observe(&started("t"));
        sessions.observe(&completed());
        if scope == ApprovalScopeKind::ThisProject {
            list[0].revoked = true;
        }
        let after = applicable(&list, "fixture", "project", 10);
        assert!(after.is_empty());
        a.session = "t".into();
        assert!(sessions.begin(
            &mut a,
            Launch {
                approvals: &after,
                ..launch(&env)
            }
        ));
    }
}

#[test]
fn incomplete_or_ambiguous_launch_cannot_authorize_resume() {
    for events in [
        vec![],
        vec![started("t")],
        vec![completed()],
        vec![started(""), completed()],
        vec![started("wrong"), started("t"), completed()],
        vec![started("t"), json!({"type":"turn.failed"}), completed()],
    ] {
        let mut a = fixture("app-server", "", "");
        let env = choose(&a).env(&a);
        let mut sessions = Sessions::default();
        sessions.begin(&mut a, launch(&env));
        for event in events {
            sessions.observe(&event);
        }
        a.session = "t".into();
        assert!(sessions.begin(&mut a, launch(&env)));
    }
    let mut a = fixture("cli", "unknown", "");
    let mut sessions = Sessions::default();
    let env = choose(&a).env(&a);
    assert!(!sessions.begin(&mut a, launch(&env)));
    sessions.observe(&started("unknown"));
    sessions.observe(&completed());
    a.settings[0].1 = "app-server".into();
    assert!(sessions.begin(&mut a, launch(&env)));
    a.session = "unknown".into();
    a.settings[0].1 = "cli".into();
    assert!(sessions.begin(&mut a, launch(&env)));
}

#[test]
fn permission_mismatch_or_reuse_never_sends_input() {
    let mut a = fixture("app-server", "t", "");
    for path in [
        "/cwd",
        "/approvalPolicy",
        "/sandbox/type",
        "/sandbox/networkAccess",
        "/sandbox",
    ] {
        let mut d = choose(&a);
        assert!(!d.persistent());
        assert!(d.start(&a).is_empty());
        d.prepare(&a).unwrap();
        assert!(d.prepare(&a).is_err());
        d.start(&a);
        assert!(d.start(&a).is_empty());
        init(&mut *d);
        let mut result = json!({"thread":{"id":"t","status":{"type":"idle"}},
            "cwd":"/synthetic","approvalPolicy":"on-request","sandbox":{"type":"readOnly","networkAccess":false}});
        *result.pointer_mut(path).unwrap() = match path {
            "/cwd" => json!("/other"),
            "/approvalPolicy" => json!("never"),
            "/sandbox/type" => json!("dangerFullAccess"),
            "/sandbox/networkAccess" => json!(true),
            _ => Value::Null,
        };
        let r = d.on_line(&json!({"id":2,"result":result}));
        assert!(r.send.is_empty());
        assert_eq!(r.shapes[0]["type"], "turn.failed");
        assert!(d.next_turn(&a).is_empty());
        assert!(d.prepare(&a).is_err());
    }
    a.runtime = "auto".into();
    for roots in [json!([]), json!(["/synthetic"]), json!(["/other"]), Value::Null] {
        let mut d = choose(&a);
        d.prepare(&a).unwrap();
        d.start(&a);
        init(&mut *d);
        let r = d.on_line(
            &json!({"id":2,"result":{"thread":{"id":"t","status":{"type":"idle"}},
            "cwd":"/synthetic","approvalPolicy":"never",
            "sandbox":{"type":"workspaceWrite","networkAccess":false,"writableRoots":roots}}}),
        );
        assert_eq!(r.send.is_empty(), roots.is_null() || roots == json!(["/other"]));
    }
    a.runtime = "unknown".into();
    assert!(choose(&a).prepare(&a).is_err());
}

#[test]
fn stop_during_open_cannot_start_a_late_turn() {
    let a = fixture("app-server", "t", "");
    let mut d = choose(&a);
    d.prepare(&a).unwrap();
    d.start(&a);
    init(&mut *d);
    assert!(d.on_stop().is_empty());
    let late = open(&mut *d, "t", "idle");
    assert!(late.send.is_empty() && late.shapes.is_empty());
    assert!(d.next_turn(&a).is_empty());
}

fn steer_request(d: &mut dyn Driver) -> Value {
    let line = d
        .codex_steering()
        .unwrap()
        .request("codex-rpc-fixture", "second", &[], std::time::Instant::now())
        .unwrap();
    serde_json::from_str(&line).unwrap()
}

#[test]
fn steer_uses_current_turn_and_never_resolves_a_tool_approval() {
    let mut cli = choose(&fixture("cli", "", ""));
    assert!(cli.codex_steering().is_none());
    let mut d = active();
    let ask = json!({"id":"approval","method":"item/commandExecution/requestApproval",
        "params":{"threadId":"t","turnId":"x","command":"mock"}});
    assert_eq!(d.on_line(&ask).shapes[0]["type"], "bp.ask");
    let req = steer_request(&mut *d);
    assert_eq!(req["method"], "turn/steer");
    assert_eq!(
        req["params"],
        json!({"threadId":"t","expectedTurnId":"x","clientUserMessageId":req["id"],
        "input":[{"type":"text","text":"second"}]})
    );
    let lane = d.codex_steering().unwrap();
    assert!(lane
        .request("codex-rpc-fixture", "overlap", &[], std::time::Instant::now())
        .is_err());
    let ack = json!({"id":req["id"],"result":{"turnId":"x"}});
    let accepted = d.on_line(&ack);
    assert!(accepted.send.is_empty());
    assert_eq!(accepted.shapes[0]["ok"], true);
    assert!(d.on_line(&ack).shapes.is_empty());
    assert_eq!(d.answer(&ask, "deny").len(), 1);
    assert!(!d.closes_stdin());
    let tool = d.on_line(
        &json!({"method":"item/completed","params":{"threadId":"t","turnId":"x",
        "item":{"type":"mcpToolCall","id":"tool","server":"fixture","tool":"list","status":"completed"}}}),
    );
    assert_eq!(tool.shapes[0]["item"]["type"], "mcp_tool_call");
}

#[test]
fn steer_failure_never_replays_or_ends_the_original_turn() {
    for result in [
        json!({"error":{"code":-32601,"message":"missing method"}}),
        json!({"error":{"code":-32602,"message":"invalid parameters"}}),
        json!({"error":{"code":-32600,"message":"stale turn"}}),
        json!({"result":{"turnId":"other"}}),
        json!({"result":{}}),
    ] {
        let mut d = active();
        let request = steer_request(&mut *d);
        let mut response = result.clone();
        response["id"] = request["id"].clone();
        let failure = d.on_line(&response);
        assert!(failure.send.is_empty());
        assert_eq!(failure.shapes.len(), 1);
        assert_eq!(failure.shapes[0]["type"], "bp.steer");
        assert_eq!(failure.shapes[0]["ok"], false);
        assert!(!d.closes_stdin());
        if result["error"]["code"] == -32601 {
            assert!(failure.shapes[0]["summary"].as_str().unwrap().contains("does not support"));
            assert!(d
                .codex_steering()
                .unwrap()
                .request("codex-rpc-fixture", "again", &[], std::time::Instant::now())
                .is_err());
        } else if result.get("error").is_some() {
            assert!(failure.shapes[0]["summary"].as_str().unwrap().contains("rejected"));
        }
        let end = d.on_line(&json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"x","status":"completed"}}}));
        assert_eq!(end.shapes.len(), 1);
        assert_eq!(end.shapes[0]["type"], "turn.completed");
    }
}

#[test]
fn indeterminate_steer_errors_do_not_claim_rejection_or_disable_steering() {
    let mut d = active();
    for mut response in [
        json!({"error":{"code":-32603,"message":"private diagnostic"}}),
        json!({"error":{"code":-32001,"message":"unknown server condition"}}),
        json!({"error":{"code":-32600,"message":null}}),
        json!({"error":{"code":-32601}}),
        json!({"error":{"code":-32601,"message":"broken"},"result":{"turnId":"x"}}),
    ] {
        let req = steer_request(&mut *d);
        response["id"] = req["id"].clone();
        let failure = d.on_line(&response);
        assert!(failure.send.is_empty());
        assert_eq!(failure.shapes.len(), 1);
        assert_eq!(failure.shapes[0]["summary"], super::super::steer::UNKNOWN);
        assert_eq!(failure.shapes[0]["ok"], false);
        assert!(d.on_line(&response).shapes.is_empty());
    }
    let req = steer_request(&mut *d);
    let ack = d.on_line(&json!({"id":req["id"],"result":{"turnId":"x"}}));
    assert_eq!(ack.shapes[0]["ok"], true);
}

#[test]
fn no_ack_timeout_cancel_and_late_child_reply_are_single_shot() {
    use std::time::{Duration, Instant};
    let mut d = active();
    let now = Instant::now();
    assert!(d
        .codex_steering()
        .unwrap()
        .request("wrong-child", "text", &[], now)
        .is_err());
    let request = steer_request(&mut *d);
    let ack = json!({"id":request["id"],"result":{"turnId":"x"}});
    let future = now + Duration::from_secs(20);
    let lane = d.codex_steering().unwrap();
    assert!(lane.overdue(now).is_none());
    assert_eq!(lane.overdue(future).unwrap()["ok"], false);
    assert!(lane.overdue(future).is_none());
    let current = steer_request(&mut *d);
    assert_ne!(current["id"], request["id"]);
    assert!(d.on_line(&ack).shapes.is_empty());
    let end = d.on_line(
        &json!({"method":"turn/completed","params":{"threadId":"t","turn":{"id":"x","status":"completed"}}}),
    );
    assert_eq!(end.shapes.len(), 2);
    assert_eq!(end.shapes[0]["ok"], false);
    assert_eq!(end.shapes[1]["type"], "turn.completed");
    assert!(end.send.is_empty());
    assert!(d
        .on_line(&json!({"id":current["id"],"result":{"turnId":"x"}}))
        .shapes
        .is_empty());
    let mut d = active();
    steer_request(&mut *d);
    assert!(d.codex_steering().unwrap().close().is_some());
    assert_eq!(d.on_stop().len(), 1);
    assert!(d.on_line(&ack).shapes.is_empty());
    assert!(d
        .codex_steering()
        .unwrap()
        .request("codex-rpc-fixture", "another", &[], now)
        .is_err());
}

/// Optional offline benchmark pipe. The harness supplies a synthetic HOME, HTTP
/// mock and provider lines. This test never launches a provider or contacts a hub.
#[test]
#[ignore = "requires the isolated loopback benchmark harness"]
fn codex_transport_bench_pipe() {
    use std::io::{self, BufRead, Write};
    let cwd = std::env::current_dir().unwrap();
    assert_eq!(std::env::var_os("CODEX_HOME").unwrap(), cwd.as_os_str());
    assert!(cwd.join(".offline-benchmark").is_file());
    let mut lines = io::stdin().lock().lines();
    let emit = |v: Value| {
        println!("BP:{v}");
        io::stdout().flush().unwrap();
    };
    emit(json!("ready"));
    let mut sessions = super::super::isolation::Sessions::default();
    while let Some(line) = lines.next() {
        let p: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let mut a = fixture(s(&p, "mode"), s(&p, "session"), s(&p, "speed"));
        a.cwd = cwd.to_str().unwrap().into();
        a.codex_home = a.cwd.clone();
        if p["workspace"] == "second" {
            let second = cwd.join("workspace2");
            std::fs::create_dir_all(&second).unwrap();
            a.cwd = second.to_str().unwrap().into();
        }
        if p["instructions"] == "second" {
            a.prompt = "Replacement instructions".into()
        }
        if p["interaction"] == "second" {
            a.interaction = "supervised".into()
        }
        if p["message"] == "second" {
            a.text = "Second synthetic message".into()
        }
        a.model = "gpt-6.2-sol".into();
        a.mcp_url = format!(
            "http://127.0.0.1:{}/mcp?k=fixture-only",
            p["port"].as_u64().unwrap()
        );
        a.speed_args = crate::agents::speed::how(&Value::Null, "codex", &a.model, &a.speed).args;
        let mut d = choose(&a);
        d.prepare(&a).unwrap();
        let env = d.env(&a);
        let account = match s(&p, "account") {
            "unbound" => None,
            "second" => Some(("second", 1)),
            "renewed" => Some(("first", 2)),
            _ => Some(("first", 1)),
        };
        let grants = if p["grant"] == "revoked" {
            vec![]
        } else {
            vec!["fixture-grant".into()]
        };
        let reset = sessions.begin(
            &mut a,
            super::super::isolation::Launch {
                account,
                program: std::path::Path::new("codex"),
                account_args: &[],
                project: "fixture",
                root: cwd.to_str().unwrap(),
                env: &env,
                sandbox: None,
                grants: &grants,
                approvals: &[],
            },
        );
        let _hold = d.take_files();
        emit(json!({"args":d.argv(&a),"env":env,"send":d.start(&a),"close":d.closes_stdin(),"reset":reset}));
        for line in lines.by_ref() {
            let v: Value = serde_json::from_str(&line.unwrap()).unwrap();
            if v.is_null() {
                break;
            }
            if let Some(text) = v["benchSteer"].as_str() {
                let line = d
                    .codex_steering()
                    .unwrap()
                    .request(&a.gen, text, &[], std::time::Instant::now())
                    .unwrap();
                emit(json!({"send":[line],"shapes":[]}));
                continue;
            }
            let r = d.on_line(&v);
            for shape in &r.shapes {
                sessions.observe(shape);
            }
            emit(json!({"send":r.send,"shapes":r.shapes}));
        }
    }
}
