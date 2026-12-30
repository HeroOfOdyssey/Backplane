//! Opt-in Codex v2 stdio transport. A driver owns one turn. An eligible
//! process can serve a later driver after a fresh launch check.
//! Never replay a prompt through exec after an ambiguous RPC failure.
use super::{c, CodexDriver, Driver, Reaction, TurnIn};
use crate::agents::providers::AskInfo;
use serde_json::{json, Value};

#[cfg(test)]
mod tests;

#[derive(Default, PartialEq)]
enum Phase {
    #[default]
    New,
    Prepared,
    Initialize,
    Opening,
    Starting,
    Running,
    Done,
}

#[derive(Default)]
pub(super) struct AppServer {
    steering: super::steer::Lane,
    generation: String,
    phase: Phase,
    open: Value,
    input: Value,
    thread: String,
    previous: String,
    turn: String,
    usage: Value,
    warm: bool,
    clean_completion: bool,
    tainted: bool,
    idle_slot: Option<tokio::sync::SemaphorePermit<'static>>,
}

fn rpc(id: u64, method: &str, params: Value) -> String {
    json!({"id":id,"method":method,"params":params}).to_string()
}

fn s<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

// Older servers can ignore unknown turn fields. Reject before submitting input.
fn supports_tier(agent: &str) -> bool {
    let Some((_, version)) = agent.split_whitespace().next().and_then(|a| a.split_once('/')) else {
        return false;
    };
    let mut parts = version.split('.');
    matches!(
        (parts.next(), parts.next().and_then(|n| n.parse::<u32>().ok())),
        (Some("0"), Some(180..))
    )
}

impl AppServer {
    fn fail(&mut self, message: &str) -> Reaction {
        self.phase = Phase::Done;
        Reaction {
            shapes: vec![json!({"type":"turn.failed","error":{"message":message}})],
            ..Default::default()
        }
    }

    fn response(&mut self, line: &Value) -> Reaction {
        let mut out = Reaction::default();
        if self.phase == Phase::Running {
            out.shapes
                .extend(self.steering.reply(line, std::time::Instant::now()));
            return out;
        }
        let expected = match self.phase {
            Phase::Initialize => 1,
            Phase::Opening => 2,
            Phase::Starting => 3,
            _ => return out,
        };
        if if self.warm { line["id"] != format!("warm-{}", self.generation) } else { line["id"] != expected } {
            return out;
        }
        if let Some(message) = line["error"]["message"].as_str() {
            return self.fail(message);
        }
        let result = &line["result"];
        match self.phase {
            Phase::Initialize => {
                if !supports_tier(s(result, "userAgent")) {
                    return self.fail("Codex app server requires a compatible 0.180+ CLI. Update Codex or select CLI in Settings > Agents.");
                }
                self.phase = Phase::Opening;
                out.send
                    .push(json!({"method":"initialized","params":{}}).to_string());
                let method = if self.thread.is_empty() {
                    "thread/start"
                } else {
                    "thread/resume"
                };
                let params = self.open.take();
                self.open = json!({"cwd":params["cwd"], "approvalPolicy":params["approvalPolicy"],
                "sandbox":match s(&params,"sandbox") {
                    "read-only"=>"readOnly", "workspace-write"=>"workspaceWrite", _=>"dangerFullAccess"
                }});
                out.send.push(rpc(2, method, params));
            }
            Phase::Opening => {
                let thread = &result["thread"];
                let id = s(thread, "id");
                if id.is_empty()
                    || (!self.thread.is_empty() && id != self.thread)
                    || (self.thread.is_empty() && id == self.previous)
                {
                    return self.fail("Codex returned a different conversation. No message sent.");
                }
                if thread["status"]["type"] != "idle" {
                    return self.fail("Codex conversation is busy or unavailable. No message sent.");
                }
                if result["cwd"] != self.open["cwd"]
                    || result["approvalPolicy"] != self.open["approvalPolicy"]
                    || result["sandbox"]["type"] != self.open["sandbox"]
                    || (self.open["sandbox"] != "dangerFullAccess"
                        && result["sandbox"]["networkAccess"] != false)
                    || (self.open["sandbox"] == "workspaceWrite"
                        && !result["sandbox"]["writableRoots"]
                            .as_array()
                            .is_some_and(|roots| roots.iter().all(|root| root == &self.open["cwd"])))
                {
                    return self.fail(
                        "Codex did not confirm the requested workspace and permissions. No message sent.",
                    );
                }
                self.phase = Phase::Starting;
                self.thread = id.into();
                self.input["threadId"] = json!(id);
                out.shapes.push(json!({"type":"thread.started","thread_id":id}));
                out.send.push(rpc(3, "turn/start", self.input.take()));
            }
            Phase::Starting => {
                let id = s(&result["turn"], "id");
                if id.is_empty() {
                    return self.fail("Codex did not return a turn ID.");
                }
                self.turn = id.into();
                if self.warm {
                    out.shapes.push(json!({"type":"thread.started","thread_id":self.thread}));
                }
                self.steering.activate(&self.generation, &self.thread, &self.turn);
                self.phase = Phase::Running;
            }
            _ => {}
        }
        out
    }

    fn request(&self, line: &Value) -> Reaction {
        let mut out = Reaction::default();
        if self.ask_info(line).is_some() {
            out.shapes.push(json!({"type":"bp.ask","request":line}));
        } else {
            // Never grant an unsupported permission, run a tool, or answer as a different turn.
            out.send.push(
                json!({"id":line["id"], "error":{"code":-32601,
                "message":"Request unavailable for this Backplane turn"}})
                .to_string(),
            );
        }
        out
    }

    fn owns(&self, p: &Value) -> bool {
        self.phase == Phase::Running && p["threadId"] == self.thread && p["turnId"] == self.turn
    }

    fn event(&mut self, method: &str, p: &Value) -> Reaction {
        let mut out = Reaction::default();
        if self.phase != Phase::Running || p["threadId"] != self.thread {
            return out;
        }
        if method == "turn/completed" {
            let turn = &p["turn"];
            if turn["id"] != self.turn {
                return out;
            }
            self.phase = Phase::Done;
            if turn["status"] != "completed" {
                return self.fail(
                    turn["error"]["message"]
                        .as_str()
                        .unwrap_or("Codex turn interrupted"),
                );
            }
            self.clean_completion = !self.tainted && self.steering.unused();
            out.shapes
                .push(json!({"type":"turn.completed","usage":self.usage.take()}));
            return out;
        }
        if !self.owns(p) {
            return out;
        }
        let item = &p["item"];
        let shape = match method {
            "item/agentMessage/delta" => json!({"type":"item.delta","text":p["delta"]}),
            "item/completed" => {
                let id = &item["id"];
                let mapped = match s(item, "type") {
                    "agentMessage" => json!({"id":id,"type":"agent_message","text":item["text"]}),
                    "commandExecution" => {
                        json!({"id":id,"type":"command_execution","command":item["command"],
                        "aggregated_output":item["aggregatedOutput"],"exit_code":item["exitCode"],"status":item["status"]})
                    }
                    "fileChange" => {
                        json!({"id":id,"type":"file_change","changes":item["changes"],"status":item["status"]})
                    }
                    "mcpToolCall" => {
                        json!({"id":id,"type":"mcp_tool_call","server":item["server"],"tool":item["tool"],"status":item["status"]})
                    }
                    "reasoning" => {
                        let summary = item["summary"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join("\n");
                        json!({"id":id,"type":"reasoning","text":summary})
                    }
                    _ => return out,
                };
                json!({"type":"item.completed","item":mapped})
            }
            "turn/plan/updated" => {
                let items: Vec<_> = p["plan"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|step| {
                        let status = if step["status"] == "inProgress" {
                            "in_progress"
                        } else {
                            s(step, "status")
                        };
                        json!({"text":step["step"],"status":status})
                    })
                    .collect();
                json!({"type":"item.updated","item":{"type":"todo_list","items":items}})
            }
            "thread/tokenUsage/updated" => {
                let usage = &p["tokenUsage"];
                let total = &usage["total"];
                if total["outputTokens"].is_u64() {
                    self.usage = json!({"input_tokens":total["inputTokens"],"output_tokens":total["outputTokens"],
                        "cached_input_tokens":total["cachedInputTokens"],"reasoning_output_tokens":total["reasoningOutputTokens"],
                        "cache_write_input_tokens":total["cacheWriteInputTokens"]});
                }
                json!({"type":"context.usage","used":usage["last"]["totalTokens"],"window":usage["modelContextWindow"]})
            }
            _ => return out,
        };
        out.shapes.push(shape);
        out
    }
}

impl Driver for AppServer {
    fn park_codex(&mut self) -> bool {
        static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
        if self.warm_session().is_none() { return false }
        self.idle_slot = SLOTS.try_acquire().ok();
        self.idle_slot.is_some()
    }

    fn warm_session(&self) -> Option<&str> {
        (self.clean_completion && !self.tainted).then_some(self.thread.as_str())
    }

    fn warm_request(&mut self) -> Option<String> {
        // start() has prepared the new input; initialize and thread/resume
        // are unnecessary only when the actor retained the identical session.
        if self.phase != Phase::Initialize || self.thread.is_empty() || self.generation.is_empty() {
            return None;
        }
        self.phase = Phase::Starting;
        self.warm = true;
        self.input["threadId"] = json!(self.thread);
        Some(json!({"id":format!("warm-{}",self.generation),"method":"turn/start","params":self.input.take()}).to_string())
    }

    fn codex_steering(&mut self) -> Option<&mut super::steer::Lane> {
        Some(&mut self.steering)
    }
    fn prepare(&mut self, a: &TurnIn) -> Result<(), String> {
        if self.phase != Phase::New {
            return Err("A Codex app-server driver can only launch one turn".into());
        }
        // app-server rejects -p. Use the same profile builder, but never install a
        // speed in the session. Secret headers remain environment references.
        let extra = [
            a.mcp.codex_args.clone(),
            crate::mcpx::gen::codex_approve(&a.mcp.ids, &a.runtime),
        ]
        .concat();
        let profile = c::profile_toml(&CodexDriver::args_in(a, &extra));
        let config: Value = toml::from_str(&profile).map_err(|_| "Invalid Codex app-server profile")?;
        let tier = match a.speed.as_str() {
            "" => "default",
            "fast" => "priority",
            "ultrafast" => "ultrafast",
            _ => return Err("Unknown Codex speed".into()),
        };
        let (sandbox, approval) = match a.runtime.as_str() {
            "" | "full-access" => ("danger-full-access", "never"),
            "approval-required" => ("read-only", "on-request"),
            "auto" | "auto-accept-edits" => ("workspace-write", "never"),
            _ => return Err("Unknown Codex permissions".into()),
        };
        self.previous = a.session.clone();
        self.open = json!({"cwd":a.cwd,"sandbox":sandbox,"approvalPolicy":approval,"config":config});
        if !a.model.is_empty() {
            self.open["model"] = json!(a.model);
        }
        self.input = json!({"serviceTierForTurn":tier});
        if let Some(e) = self.open["config"]["model_reasoning_effort"].as_str() {
            self.input["effort"] = json!(e);
        }
        self.phase = Phase::Prepared;
        Ok(())
    }

    fn argv(&self, _: &TurnIn) -> Vec<String> {
        vec!["app-server".into(), "--listen".into(), "stdio://".into()]
    }

    fn env(&self, a: &TurnIn) -> Vec<(String, String)> {
        CodexDriver::new().env(a)
    }

    fn start(&mut self, a: &TurnIn) -> Vec<String> {
        if self.phase != Phase::Prepared {
            return vec![];
        }
        self.phase = Phase::Initialize;
        self.generation = a.gen.clone();
        // Recall is authorized only after the actor resolves the launch boundary.
        let mut input: Vec<Value> = a
            .images
            .iter()
            .map(|path| json!({"type":"localImage","path":path}))
            .collect();
        input.push(json!({"type":"text","text":if a.text.is_empty() { " " } else { &a.text }}));
        self.input["input"] = Value::Array(input);
        // The actor validates the resolved account, environment and OS sandbox
        // after prepare. The earlier ID can veto a stale reply, never authorize resume.
        self.thread = a.session.clone();
        if !self.thread.is_empty() {
            self.open["threadId"] = json!(self.thread);
            self.open["excludeTurns"] = json!(true);
        }
        vec![rpc(
            1,
            "initialize",
            json!({"clientInfo":{"name":"backplane","version":env!("CARGO_PKG_VERSION")}}),
        )]
    }

    fn on_line(&mut self, line: &Value) -> Reaction {
        if let Some(method) = line["method"].as_str() {
            if line.get("id").is_some() || method == "error"
                || (matches!(method, "item/started" | "item/completed")
                    && !matches!(s(&line["params"]["item"], "type"), "userMessage" | "agentMessage" | "reasoning")) {
                self.tainted = true;
            }
        }
        if self.phase == Phase::Done {
            return Reaction::default();
        }
        let mut out = match (line["method"].as_str(), line.get("id").is_some()) {
            (Some(_), true) => self.request(line),
            (None, true) => self.response(line),
            (Some(method), false) => self.event(method, &line["params"]),
            _ => Reaction::default(),
        };
        if self.phase == Phase::Done {
            if let Some(unconfirmed) = self.steering.close() {
                out.shapes.insert(0, unconfirmed);
            }
        }
        out
    }

    fn ask_info(&self, req: &Value) -> Option<AskInfo> {
        let p = &req["params"];
        if !self.owns(p) {
            return None;
        }
        let (tool, detail) = match s(req, "method") {
            "item/commandExecution/requestApproval" if p["command"].is_string() => {
                ("Codex command", s(p, "command"))
            }
            "item/fileChange/requestApproval" if p["grantRoot"].is_string() => {
                ("Codex file change", s(p, "grantRoot"))
            }
            _ => return None,
        };
        Some(AskInfo {
            kind: "approval".into(),
            tool: tool.into(),
            detail: format!("{detail}\n{}", s(p, "reason")).trim().into(),
            ..Default::default()
        })
    }

    fn answer(&mut self, req: &Value, answer: &str) -> Vec<String> {
        if self.ask_info(req).is_none() {
            return vec![];
        }
        let decision = if matches!(answer, "accept" | "session") {
            "accept"
        } else {
            "decline"
        };
        vec![json!({"id":req["id"],"result":{"decision":decision}}).to_string()]
    }

    fn on_stop(&mut self) -> Vec<String> {
        let active = self.phase == Phase::Running;
        // Actor records any outstanding delivery as unknown before interruption.
        self.steering.close();
        self.phase = Phase::Done;
        if active {
            vec![rpc(
                4,
                "turn/interrupt",
                json!({"threadId":self.thread,"turnId":self.turn}),
            )]
        } else {
            vec![]
        }
    }

    fn closes_stdin(&self) -> bool {
        self.phase == Phase::Done
    }
}
