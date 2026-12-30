//! Native immediate input. Do not touch the unread ledger, queued messages,
//! deferred rides, approvals, streamed answer or lifecycle of the running turn.
use super::{
    providers::codex::{isolation::RPC_GEN, steer},
    *,
};

pub(super) struct Scope {
    launch: Launch,
    verified: bool,
    // The driver permits just one pending steer. The most recently posted
    // message may have been refused locally while its predecessor is still
    // on the wire. Only an actual enqueue changes the receipt number.
    posted: u64,
    sent: u64,
}

#[derive(PartialEq)]
struct Launch {
    generation: String,
    recall: bool,
    project: String,
    root: String,
    bot: String,
    cwd: String,
    model: String,
    effort: String,
    speed: String,
    runtime: String,
    interaction: String,
    account: String,
    fallback: String,
    sandbox: sandbox::Policy,
    tools: String,
    stop: u64,
}

impl From<Launch> for Scope {
    fn from(launch: Launch) -> Self {
        Self {
            launch,
            verified: false,
            posted: 0,
            sent: 0,
        }
    }
}

impl Scope {
    pub(super) fn warm_candidate(&self) -> bool {
        self.verified && self.posted == 0 && !self.launch.recall && self.launch.fallback.is_empty()
    }
    // Route selection may wait for a login check. In the meantime the
    // thread may have been rebound or changed projects. Do not mistake
    // a snapshot taken after that wait for the child's launch identity.
    pub(super) fn at_launch(
        mut self,
        root: &str,
        bot: &str,
        selected: &str,
        actual: Option<&(String, u64)>,
        sandbox: &sandbox::Selection,
        recall: bool,
    ) -> Self {
        self.verified = self.launch.root == root
            && self.launch.recall == recall
            && self.launch.bot == bot
            && self.launch.project == sandbox.project
            && self.launch.root == sandbox.root
            && self.launch.sandbox == sandbox.policy
            && self.launch.route_matches(selected, actual);
        self
    }
}

impl Launch {
    fn route_matches(&self, selected: &str, actual: Option<&(String, u64)>) -> bool {
        if self.account.is_empty() {
            return selected.is_empty() && actual.is_none() && self.fallback.is_empty();
        }
        let Ok(binding) = serde_json::from_str::<Value>(&self.account) else {
            return false;
        };
        if binding["id"].as_str() != Some(selected) {
            return false;
        }
        let login = if self.fallback.is_empty() {
            binding
        } else {
            let Ok(fallback) = serde_json::from_str::<Value>(&self.fallback) else {
                return false;
            };
            if selected.is_empty() || fallback["from"].as_str() != Some(selected) {
                return false;
            }
            fallback
        };
        match actual {
            None => login["id"].as_str() == Some(""),
            Some((id, epoch)) => {
                !id.is_empty()
                    && login["id"].as_str() == Some(id.as_str())
                    && login["epoch"].as_u64() == Some(*epoch)
            }
        }
    }
}

impl Agents {
    // Bind before enqueue. A message delayed behind a stop or switch must
    // never become input to a replacement child.
    pub(super) async fn for_running_turn(&self, thread: &str, cmd: Cmd) -> Cmd {
        if let Some(gen) = self.steer_gen(thread).filter(|g| g.starts_with(RPC_GEN)) {
            if matches!(&cmd, Cmd::Steer { .. })
                || self
                    .world()
                    .await
                    .threads
                    .get(thread)
                    .is_some_and(|t| t.turn == "running")
            {
                return Cmd::Bound(Box::new(cmd), gen);
            }
        }
        cmd
    }
}

impl Actor {
    pub(super) fn native_route(&self) -> bool {
        self.rpc_target.is_some() || (self.cx.running && self.rpc_scope.is_some())
    }

    pub(super) fn same_rpc_modes(&self, t: &world::T) -> bool {
        self.rpc_scope
            .as_ref()
            .map(|s| &s.launch)
            .is_some_and(|s| s.model == t.model && s.runtime == t.runtime && s.interaction == t.interaction)
    }

    pub(super) fn rpc_snapshot(
        &self,
        w: &World,
        t: &world::T,
        cwd: &str,
        gen: String,
        tools: String,
        (effort, speed): (&str, &str),
    ) -> Scope {
        let get = |key: &str| w.setting(key).to_string();
        Launch {
            generation: gen,
            recall: self.ag.recall_on(&self.th),
            project: t.project.clone(),
            root: w.roots.get(&t.project).cloned().unwrap_or_default(),
            bot: w.bot(&self.th).to_owned(),
            cwd: cwd.to_owned(),
            model: t.model.clone(),
            effort: effort.to_owned(),
            speed: speed.to_owned(),
            runtime: t.runtime.clone(),
            interaction: t.interaction.clone(),
            account: get(&crate::settings::accounts::binding_key(&self.th, "codex")),
            fallback: get(&crate::settings::accounts_hub::fallback_key(&self.th)),
            sandbox: sandbox::policy::resolve(
                &get,
                &t.project,
                std::path::Path::new(&self.ag.host.user_home),
            ),
            tools,
            stop: self.hist_ends.stop_gen(),
        }
        .into()
    }

    pub(super) fn steer_event(&self, shape: &Value) -> Value {
        self.steer_note(self.rpc_scope.as_ref().map_or(0, |s| s.sent), shape)
    }

    fn steer_note(&self, number: u64, shape: &Value) -> Value {
        let at = now_s();
        let ok = shape["ok"] == true;
        let label = if number == 0 {
            "Follow-up".to_owned()
        } else {
            format!("Follow-up {number}")
        };
        let summary = format!(
            "{label} · {}",
            shape["summary"].as_str().unwrap_or(steer::UNKNOWN)
        );
        json!({"$":"ActivityLogged","thread":self.th,"act":hub_id("s",at,self.ag.seq()),
               "tone":if ok {"info"} else {"warn"}, "kind":"steer",
               "summary":summary, "at":at})
    }

    pub(super) async fn finish_steers(&mut self) {
        if let Some(out) = self
            .driver
            .as_mut()
            .and_then(|d| d.codex_steering())
            .and_then(|s| s.close())
        {
            self.commit(vec![self.steer_event(&out)]).await;
        }
        self.rpc_scope = None;
    }

    pub(super) async fn native_steer(&mut self, text: String, mut events: Vec<Value>) -> Result<(), String> {
        // User posts have their own durable id. Queue.steer already posted the
        // message. Keep a neutral record even if this actor dies before the ACK.
        let number = self
            .rpc_scope
            .as_ref()
            .filter(|s| self.rpc_target.as_deref() == Some(s.launch.generation.as_str()))
            .map_or(0, |s| s.posted + 1);
        // Only a matching acceptance counts as a steer in the activity summary.
        let mut request = self.steer_note(number, &steer::status(true, "Delivery requested."));
        request["kind"] = json!("steer-request");
        events.push(request);
        self.ag
            .hub
            .commit_many(&events)
            .await
            .map_err(|_| "Could not save the follow-up. Nothing sent.".to_string())?;
        if let Some(s) = &mut self.rpc_scope {
            s.posted = s.posted.max(number);
        }
        match self.send_native(text).await {
            Ok(()) => {
                if let Some(s) = &mut self.rpc_scope {
                    s.sent = number;
                }
            }
            Err(reason) => {
                self.commit(vec![self.steer_note(number, &steer::status(false, reason))])
                    .await;
            }
        }
        // A successful post means stored. Only the server reply means accepted.
        Ok(())
    }

    async fn send_native(&mut self, text: String) -> Result<(), &'static str> {
        let generation = self.rpc_target.clone().ok_or(steer::INACTIVE)?;
        let target = generation.as_str();
        let active = self.rpc_scope.as_ref().ok_or(steer::INACTIVE)?;
        if !active.verified {
            return Err(steer::CHANGED);
        }
        let scope = &active.launch;
        if !self.cx.running
            || self.prov != "codex"
            || self.person
            || self.ag.stopped.load(Relaxed)
            || self.interrupt_deadline.is_some()
            || scope.generation != target
            || self.ag.steer_gen(&self.th).as_deref() != Some(target)
        {
            return Err(steer::INACTIVE);
        }
        if crate::copy::turn_gated(false) || proc::provider_disabled("codex") || self.ag.recall_on(&self.th) != scope.recall {
            return Err(steer::CHANGED);
        }
        let effort_key = format!("effort.{}", self.th);
        let speed_key = format!("speed.{}", self.th);
        let (t, cwd, bot, effort) = {
            let w = self.ag.world().await;
            let t = w.threads.get(&self.th).ok_or(steer::INACTIVE)?;
            if t.turn != "running" || t.deleted || t.archived || t.provider != "codex" {
                return Err(steer::INACTIVE);
            }
            (
                t.clone(),
                w.cwd(&self.th),
                w.bot(&self.th).to_owned(),
                w.setting(&effort_key).to_string(),
            )
        };
        let policy = crate::enterprise::policy::wait_for_initial_sync(
            &self.ag.hub.cfg.home,
            crate::enterprise::policy::INITIAL_SYNC_WAIT,
        )
        .await;
        let model = crate::settings::models::sanitize_model_now("codex", &t.model);
        if policy.check_llm("codex", &model, None, &effort).is_err() {
            return Err(steer::CHANGED);
        }
        let (body, images) = if text.contains('$') {
            let host = self.ag.host.clone();
            let cwd = cwd.clone();
            let bot = bot.clone();
            let project = t.project.clone();
            tokio::task::spawn_blocking(move || {
                let all = skills::index(
                    &skills::env_from(&host.user_home, &host.home, host.kistack.as_deref()),
                    &cwd,
                );
                let found = skills::for_thread(&all, "codex", &model, &project, &bot);
                inputs::driver_input(skills::prepare(&text, &found, "codex", false))
            })
            .await
            .map_err(|_| steer::UNSENT)?
        } else {
            inputs::driver_input(text)
        };
        // Do not hold the world lock while consulting policy, skills or MCP.
        // Re-read the thread after these awaits before writing to the child.
        let tools = crate::mcpx::svc::fingerprint(&self.th, "codex", &cwd).await;
        let w = self.ag.world().await;
        let live = w.threads.get(&self.th).ok_or(steer::INACTIVE)?;
        // A steer cannot change the effort or service tier of turn/start.
        // Compare both preferences with the launch and the effort checked
        // by policy, using the same read guard through the stdin enqueue.
        let live_effort = w.setting(&effort_key);
        let live_speed = w.setting(&speed_key);
        let current = self
            .rpc_snapshot(
                &w,
                &t,
                &cwd,
                target.to_owned(),
                tools,
                (&live_effort, &live_speed),
            )
            .launch;
        if live_effort != effort || bot != current.bot || scope != &current {
            return Err(steer::CHANGED);
        }
        if live.turn != "running"
            || live.archived
            || live.deleted
            || live.provider != "codex"
            || live.project != current.project
            || w.cwd(&self.th) != current.cwd
            || !self.same_rpc_modes(live)
            || self.hist_ends.stop_gen() != current.stop
            || self.ag.steer_gen(&self.th).as_deref() != Some(target)
        {
            return Err(steer::INACTIVE);
        }
        let child = self
            .live_proc
            .as_ref()
            .filter(|p| !p.person)
            .ok_or(steer::INACTIVE)?;
        let lane = self
            .driver
            .as_mut()
            .and_then(|d| d.codex_steering())
            .ok_or(steer::INACTIVE)?;
        if !lane.owns_session(&live.session) {
            return Err(steer::INACTIVE);
        }
        let line = lane.request(target, &body, &images, Instant::now())?;
        child.input.try_send(line).map_err(|_| {
            lane.unsent();
            steer::UNSENT
        })
    }
}
