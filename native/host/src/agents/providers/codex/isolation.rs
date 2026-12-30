//! Session continuity is more sensitive than child lifetime. Codex can restore
//! developer messages on resume even when the new launch supplies different ones.
//! Consume the last completed binding before giving the child any input. The
//! Hub stores a proof of that binding, never the session ID or launch inputs.
use super::{TurnIn, TRANSPORT};
use crate::agents::proc::file_work;
use crate::plat::fs::{self as platform, DirBuilderExt, MetadataExt, OpenOptionsExt};
use crate::present::bot_tasks::{ApprovalScopeKind, PersonalApprovalGrant};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::Path;

type Stamp = [u8; 32];

// Bind the mode to the process generation, not a mutable setting read again
// on a permission request. Never inherit a previous process's session approval.
pub const RPC_GEN: &str = "codex-rpc-";

pub fn generation(id: String, rpc: bool) -> String {
    if rpc {
        format!("{RPC_GEN}{id}")
    } else {
        id
    }
}

/// Match the effective scope of has_active_timebox_grant. This is a continuity
/// check only. The Hub still enforces each grant at the time of the tool call.
pub fn applicable<'a>(
    grants: &'a [PersonalApprovalGrant],
    thread: &str,
    project: &str,
    now_ms: u64,
) -> Vec<&'a PersonalApprovalGrant> {
    grants
        .iter()
        .filter(|g| {
            !g.revoked
                && match g.scope {
                    ApprovalScopeKind::ThisProject => {
                        !project.trim().is_empty()
                            && g.project.as_deref().map(str::trim) == Some(project.trim())
                    }
                    ApprovalScopeKind::UntilTime => {
                        g.thread == thread && g.expires_at_ms.is_some_and(|end| now_ms < end)
                    }
                    _ => false,
                }
        })
        .collect()
}

/// Resolved launch inputs, including the actual fallback account, not the user's
/// preferred account. Do not derive Debug or serialize this structure.
pub struct Launch<'a> {
    pub account: Option<(&'a str, u64)>,
    pub program: &'a Path,
    pub account_args: &'a [String],
    pub project: &'a str,
    pub root: &'a str,
    pub env: &'a [(String, String)],
    pub sandbox: Option<(&'a [String], &'a [(String, String)])>,
    pub grants: &'a [String],
    pub approvals: &'a [&'a PersonalApprovalGrant],
}

impl Launch<'_> {
    fn stamp(&self, a: &TurnIn) -> Option<Stamp> {
        let (account, epoch) = self.account?;
        if account.is_empty()
            || epoch == 0
            || a.codex_home.is_empty()
            || a.cwd.is_empty()
            || a.thread.is_empty()
        {
            return None;
        }
        // The Hub mints a new URL and bearer for every process. Exclude only
        // that exact pair, never third-party grants or arbitrary query strings.
        let (url, key) = super::c::split_key(&a.mcp_url);
        let suffix = format!("/mcp/{}.{}", a.thread, a.gen);
        let hub = url.strip_suffix(&suffix).filter(|base| {
            !a.gen.is_empty()
                && key.len() == 64
                && key.bytes().all(|b| b.is_ascii_hexdigit())
                && self
                    .env
                    .iter()
                    .any(|(n, v)| n == super::c::BEARER_VAR && v == key)
                && base.strip_prefix("http://127.0.0.1:").is_some_and(|port| {
                    port.parse::<u16>()
                        .is_ok_and(|n| n > 0 && n.to_string() == port)
                })
        });
        let local_parts = hub.is_some() && a.pcbparts_url == format!("{url}/parts?k={key}");
        let env: Vec<_> = self
            .env
            .iter()
            .filter(|(name, value)| {
                !(hub.is_some()
                    && ((name == super::c::BEARER_VAR && value == key)
                        || (name == crate::mcpx::gen::CODEX_URL_VAR && value == &a.mcp_url)))
            })
            .collect();
        // Structured framing avoids collisions from paths/prompts containing delimiters.
        // No account data, tool secrets or prompt text retained after this call.
        let scope = (
            (
                account,
                epoch,
                self.program.to_str()?,
                self.account_args,
                &a.codex_home,
                env,
            ),
            (
                &a.thread,
                self.project,
                self.root,
                &a.cwd,
                &a.home,
                &a.model,
                &a.prompt,
            ),
            (
                &a.runtime,
                &a.interaction,
                self.sandbox,
                self.grants,
                self.approvals,
            ),
            (
                hub.is_some(),
                // A restarted Hub can rebind on a new port. Only the exact
                // local per-generation endpoint is allowed to rotate.
                if hub.is_some() { "" } else { &a.mcp_url },
                local_parts,
                if local_parts { "" } else { &a.pcbparts_url },
                &a.mcp.ids,
                &a.mcp.fingerprint,
                &a.mcp.codex_args,
            ),
        );
        Some(Sha256::digest(serde_json::to_vec(&scope).ok()?).into())
    }
}

/// The log owns the provider session ID. Bind the proof to that ID and to the
/// exact IC boundary, so copying a file or editing the boundary cannot widen it.
fn proof(scope: Stamp, session: Stamp, floor: Option<u64>) -> Stamp {
    Sha256::new()
        .chain_update(b"backplane/codex/session/v1")
        .chain_update(scope)
        .chain_update(session)
        .chain_update(floor.unwrap_or(0).to_be_bytes())
        .finalize()
        .into()
}

fn session_id(id: &str) -> Option<Stamp> {
    (!id.is_empty()).then(|| Sha256::digest(id).into())
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    guarded: bool,
    // Returning to CLI releases the session guard on success, but IC must never
    // return to an unfiltered view that includes earlier app-server turns.
    recall_guarded: bool,
    floor: Option<u64>,
    proof: Option<Stamp>,
}

impl Record {
    fn unknown() -> Self {
        Self {
            guarded: true,
            recall_guarded: true,
            ..Self::default()
        }
    }

    // The guard flags matter even without a provider session. Detect torn
    // writes and misplaced records before trusting a CLI-only flag.
    fn checksum(&self, name: &str) -> io::Result<Stamp> {
        Ok(Sha256::digest(serde_json::to_vec(&(1u8, name, self))?).into())
    }

    fn read(file: &mut File, name: &str) -> Option<Self> {
        let mut bytes = Vec::new();
        file.take(1025).read_to_end(&mut bytes).ok()?;
        if bytes.len() > 1024 {
            return None;
        }
        let (version, record, checksum): (u8, Record, Stamp) =
            serde_json::from_slice(&bytes).ok()?;
        (version == 1 && record.floor != Some(0) && record.checksum(name).ok()? == checksum)
            .then_some(record)
    }

    fn write(&self, file: &mut File, name: &str) -> io::Result<()> {
        let bytes = serde_json::to_vec(&(1u8, self, self.checksum(name)?))?;
        file.rewind()?;
        file.set_len(0)?;
        file.write_all(&bytes)?;
        file.sync_all()
    }
}

fn private_dir(parent: &Path, name: &str, private: bool) -> io::Result<std::path::PathBuf> {
    let dir = parent.join(name);
    match fs::DirBuilder::new().mode(0o700).create(&dir) {
        Ok(()) => {
            #[cfg(unix)]
            platform::sync_dir(parent)?;
        }
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }
    let meta = fs::symlink_metadata(&dir)?;
    let mask = if private { 0o077 } else { 0o022 };
    if !meta.is_dir() || meta.uid() != platform::uid() || (cfg!(unix) && meta.mode() & mask != 0) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(dir)
}

fn record_name(thread: &str) -> String {
    format!("{:x}", Sha256::digest(thread))
}

/// Lock the record itself until this turn ends. A competing or cancelled actor
/// must never overwrite a later proof. The only in-place transitions are from a
/// complete proof to a *synced* marker before dispatch, and from that marker
/// to a proof after completion. Empty and torn writes are untrusted.
fn claim(
    home: &Path,
    name: &str,
    guarded: bool,
    recall_guarded: bool,
) -> io::Result<(File, Record)> {
    if !home.is_absolute() || !fs::symlink_metadata(home)?.is_dir() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let secrets = private_dir(home, "secrets", false)?;
    let dir = private_dir(&secrets, "codex-sessions", true)?;
    let path = dir.join(name);
    let mut options = File::options();
    options
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(platform::O_NOFOLLOW | platform::O_NONBLOCK);
    let (mut file, created) = match options.create_new(true).open(&path) {
        Ok(file) => (file, true),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
            if !fs::symlink_metadata(&path)?.is_file() {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            (options.create_new(false).open(&path)?, false)
        }
        Err(err) => return Err(err),
    };
    file.try_lock().map_err(io::Error::from)?;
    let meta = file.metadata()?;
    if !meta.is_file()
        || meta.uid() != platform::uid()
        || (cfg!(unix) && meta.mode() & 0o077 != 0)
        || platform::file_nlink(&path)? != 1
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut prior = if created {
        Record::default()
    } else {
        Record::read(&mut file, name).unwrap_or_else(Record::unknown)
    };
    prior.guarded |= guarded;
    prior.recall_guarded |= recall_guarded;
    // An interrupted CLI turn after RPC may have created a new IC session.
    // Reverify the next CLI launch before allowing it to resume any session.
    Record {
        guarded: prior.recall_guarded,
        recall_guarded: prior.recall_guarded,
        ..Record::default()
    }
    .write(&mut file, name)?;
    #[cfg(unix)]
    if created {
        platform::sync_dir(&dir)?;
    }
    Ok((file, prior))
}

/// Drop a Codex proof when the thread goes on with another provider.
pub async fn invalidate(home: &Path, thread: &str) {
    let home = home.to_owned();
    let name = record_name(thread);
    let _ = file_work(move || {
        if home.join("secrets/codex-sessions").join(&name).exists() {
            let _ = claim(&home, &name, false, false);
        }
    })
    .await;
}

struct Pending {
    app: bool,
    scope: Option<Stamp>,
    expected: Option<Stamp>,
    started: Option<Stamp>,
    floor: Option<u64>,
}

#[derive(Default)]
pub struct Sessions {
    prior: Record,
    pending: Option<Pending>,
    lease: Option<(File, String)>,
}

impl Sessions {
    /// Call after account and sandbox selection, before argv or any RPC. For
    /// IC, supply the log's previous session and this turn's first sequence.
    /// Even a verified IC turn must use a new provider session.
    pub async fn begin_durable(
        &mut self,
        a: &mut TurnIn,
        launch: Launch<'_>,
        home: &Path,
        recall: Option<u64>,
    ) -> bool {
        self.lease = None;
        self.pending = None;
        let app = a.setting(TRANSPORT) == "app-server";
        let guarded = self.prior.guarded || app;
        let recall_guarded = self.prior.recall_guarded || app;
        let name = record_name(&a.thread);
        let home = home.to_owned();
        let program = launch.program.to_owned();
        let scope = launch.stamp(a);
        let claimed = file_work(move || {
            let (file, prior) = claim(&home, &name, guarded, recall_guarded)?;
            let scope = scope.and_then(|scope| {
                // Replacing a binary in place also changes the launcher.
                let m = fs::metadata(&program).ok().filter(|m| m.is_file())?;
                let identity = (
                    scope,
                    home.to_str()?,
                    m.dev(),
                    m.ino(),
                    m.len(),
                    m.mtime(),
                    m.mtime_nsec(),
                );
                Some(Sha256::digest(serde_json::to_vec(&identity).ok()?).into())
            });
            Ok::<_, io::Error>(((file, name), prior, scope))
        })
        .await;
        let scope = match claimed {
            Ok(Ok((lease, prior, scope))) => {
                self.lease = Some(lease);
                self.prior = prior;
                scope
            }
            _ => {
                self.prior = Record::unknown();
                None
            }
        };
        self.decide(a, scope, recall)
    }

    #[cfg(test)]
    pub fn begin(&mut self, a: &mut TurnIn, launch: Launch<'_>) -> bool {
        self.decide(a, launch.stamp(a), None)
    }

    fn decide(&mut self, a: &mut TurnIn, scope: Option<Stamp>, recall: Option<u64>) -> bool {
        let app = a.setting(TRANSPORT) == "app-server";
        self.prior.guarded |= app;
        self.prior.recall_guarded |= app;
        // CLI-only IC uses its historical unfiltered view. Never use such a
        // turn to establish the first boundary for guarded IC.
        let scope =
            scope.filter(|_| recall.is_none() || (recall != Some(0) && self.prior.recall_guarded));
        let id = session_id(&a.session);
        let previous_floor = self.prior.floor.take();
        let known = self.prior.proof.take().is_some_and(|previous| {
            previous_floor.is_some() == recall.is_some()
                && previous_floor <= recall
                && scope
                    .zip(id)
                    .is_some_and(|(s, id)| previous == proof(s, id, previous_floor))
        });
        let changing_recall =
            self.prior.recall_guarded && previous_floor.is_some() != recall.is_some();
        let reset = (self.prior.guarded || changing_recall) && id.is_some() && !known;
        if reset || recall.is_some() {
            a.session.clear();
        }
        let scope = scope.filter(|_| known || a.session.is_empty());
        self.pending = Some(Pending {
            app,
            scope,
            expected: session_id(&a.session),
            started: None,
            floor: scope.and(if known { previous_floor } else { recall }),
        });
        reset
    }

    pub fn recall_floor(&self) -> Option<u64> {
        self.pending.as_ref()?.floor
    }

    pub fn verified_process(&self) -> bool {
        self.lease.is_some() && self.pending.as_ref().is_some_and(|p| p.app && p.scope.is_some() && p.floor.is_none())
    }

    pub fn recall_guarded(&self) -> bool {
        self.prior.recall_guarded
    }

    /// Only driver-validated events from the actor's current child reach here.
    pub fn observe(&mut self, line: &serde_json::Value) {
        match line["type"].as_str() {
            Some("thread.started") => {
                let id = line["thread_id"].as_str().and_then(session_id);
                self.pending = self.pending.take().filter(|p| {
                    id.is_some()
                        && p.started.is_none()
                        && (p.expected.is_none() || p.expected == id)
                });
                if let Some(p) = &mut self.pending {
                    p.started = id;
                }
            }
            Some("turn.completed") => {
                if let Some(p) = self.pending.take().filter(|p| p.started.is_some()) {
                    self.prior.proof = p.scope.zip(p.started).map(|(s, id)| proof(s, id, p.floor));
                    self.prior.floor = p.floor;
                    self.prior.guarded = p.app;
                }
            }
            Some("turn.failed") => {
                self.pending = None;
                self.prior.proof = None;
            }
            _ => {}
        }
    }

    pub async fn observe_durable(&mut self, line: &serde_json::Value) {
        let completed = line["type"] == "turn.completed"
            && self.pending.as_ref().is_some_and(|p| p.started.is_some());
        self.observe(line);
        if self.pending.is_none() {
            if let Some((mut file, name)) = self.lease.take() {
                // A failed write leaves the marker or an unreadable record.
                // Neither can authorize the next launch.
                if completed {
                    let record = std::mem::take(&mut self.prior);
                    self.prior = file_work(move || {
                        if record.write(&mut file, &name).is_ok() {
                            record
                        } else {
                            Record::unknown()
                        }
                    })
                    .await
                    .unwrap_or_else(|_| Record::unknown());
                }
            }
        }
    }
}

#[cfg(test)]
mod restart {
    use super::*;
    use serde_json::json;

    const SESSION: &str = "private-provider-session";

    fn turn() -> TurnIn {
        TurnIn {
            thread: "private-thread".into(),
            codex_home: "/private-store".into(),
            cwd: "/private-project".into(),
            prompt: "private-instructions".into(),
            text: "private-input".into(),
            settings: vec![(TRANSPORT.into(), "app-server".into())],
            ..Default::default()
        }
    }

    fn launch(program: &Path) -> Launch<'_> {
        Launch {
            program,
            account: Some(("private-account", 1)),
            account_args: &[],
            project: "private-project",
            root: "/private-project",
            env: &[],
            sandbox: None,
            grants: &[],
            approvals: &[],
        }
    }

    async fn complete(s: &mut Sessions, a: &mut TurnIn, id: &str) {
        s.observe_durable(&json!({"type":"thread.started","thread_id":id}))
            .await;
        s.observe_durable(&json!({"type":"turn.completed"})).await;
        a.session = id.into();
    }

    fn path(home: &Path, a: &TurnIn) -> std::path::PathBuf {
        home.join("secrets/codex-sessions")
            .join(record_name(&a.thread))
    }

    async fn finished(home: &Path, recall: Option<u64>) -> TurnIn {
        let mut a = turn();
        let mut s = Sessions::default();
        let prog = home.join("launcher");
        fs::write(&prog, "fixture").unwrap();
        assert!(!s.begin_durable(&mut a, launch(&prog), home, recall).await);
        assert_eq!(s.recall_floor(), recall);
        complete(&mut s, &mut a, SESSION).await;
        a
    }

    #[tokio::test]
    async fn restart_reuses_only_the_proved_session_and_keeps_inputs_private() {
        let home = crate::plat::tmp::dir("codex-scope");
        let prog = home.join("launcher");
        fs::write(&prog, "fixture").unwrap();
        let mut a = turn();
        let mut s = Sessions::default();
        for (port, key) in [(40201, 'a'), (40202, 'b')] {
            a.gen = format!("codex-rpc-{port}");
            let bearer = key.to_string().repeat(64);
            let url = format!("http://127.0.0.1:{port}/mcp/{}.{}", a.thread, a.gen);
            a.mcp_url = format!("{url}?k={bearer}");
            a.pcbparts_url = format!("{url}/parts?k={bearer}");
            let env = [
                (super::super::c::BEARER_VAR.into(), bearer.clone()),
                ("MOCK_HEADER".into(), "private-credential".into()),
            ];
            let scope = Launch {
                env: &env,
                ..launch(&prog)
            };
            assert!(!s.begin_durable(&mut a, scope, &home, None).await);
            if port == 40202 {
                assert_eq!(a.session, SESSION);
            }
            complete(&mut s, &mut a, SESSION).await;
            let file = path(&home, &a);
            let body = fs::read_to_string(&file).unwrap();
            assert!(!body.contains("private-") && !body.contains(&bearer));
            assert!(!file
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains("private-"));
            #[cfg(unix)]
            {
                assert_eq!(file.metadata().unwrap().mode() & 0o777, 0o600);
                assert_eq!(
                    file.parent().unwrap().metadata().unwrap().mode() & 0o777,
                    0o700
                );
            }
            s = Sessions::default();
            a.speed = "fast".into();
            a.text = "another message".into();
        }
    }

    #[tokio::test]
    async fn restart_consumes_proof_before_dispatch_and_keeps_cli_guarded_until_success() {
        let home = crate::plat::tmp::dir("codex-handoff");
        let mut a = finished(&home, None).await;
        let prog = home.join("launcher");
        a.settings[0].1 = "cli".into();
        let mut interrupted = Sessions::default();
        assert!(
            !interrupted
                .begin_durable(&mut a, launch(&prog), &home, None)
                .await
        );
        assert_eq!(a.session, SESSION);
        interrupted
            .observe_durable(&json!({"type":"thread.started","thread_id":SESSION}))
            .await;
        drop(interrupted);
        let mut retry = Sessions::default();
        assert!(
            retry
                .begin_durable(&mut a, launch(&prog), &home, None)
                .await
        );
        assert!(a.session.is_empty());
        complete(&mut retry, &mut a, "replacement").await;
        let mut cli = Sessions::default();
        assert!(!cli.begin_durable(&mut a, launch(&prog), &home, None).await);
        assert!(!cli.prior.guarded && cli.recall_guarded());
        assert_eq!(a.session, "replacement");
    }

    #[tokio::test]
    async fn corrupt_busy_invalidated_or_mismatched_bindings_start_fresh() {
        for case in [
            "truncated",
            "extended",
            "busy",
            "failed",
            "switch",
            "wrong-id",
            "binary",
            "epoch",
            "login",
            "instructions",
            "grant",
        ] {
            let home = crate::plat::tmp::dir("codex-reset");
            let mut a = finished(&home, None).await;
            let prog = home.join("launcher");
            let mut scope = launch(&prog);
            let grants = vec!["private-grant".into()];
            let mut other = Sessions::default();
            match case {
                "truncated" => fs::write(path(&home, &a), b"[").unwrap(),
                "extended" => fs::write(path(&home, &a), [0u8; 1025]).unwrap(),
                "busy" | "failed" | "wrong-id" => {
                    assert!(
                        !other
                            .begin_durable(&mut a, launch(&prog), &home, None)
                            .await
                    );
                    if case == "failed" {
                        other.observe_durable(&json!({"type":"turn.failed"})).await;
                    } else if case == "wrong-id" {
                        complete(&mut other, &mut a, "unexpected").await;
                    }
                }
                "switch" => invalidate(&home, &a.thread).await,
                "binary" => fs::write(&prog, "replacement").unwrap(),
                "epoch" => scope.account = Some(("private-account", 2)),
                "login" => scope.account = Some(("replacement", 1)),
                "instructions" => a.prompt.push_str(" changed"),
                "grant" => scope.grants = &grants,
                _ => unreachable!(),
            }
            let mut next = Sessions::default();
            assert!(
                next.begin_durable(&mut a, scope, &home, None).await,
                "{case}"
            );
            assert!(a.session.is_empty(), "{case}");
        }
    }

    #[tokio::test]
    async fn recall_uses_only_the_proved_range_and_always_starts_a_new_provider_thread() {
        for case in [
            "same",
            "other-session",
            "other-project",
            "backwards",
            "unknown",
            "zero",
            "edited",
            "from-regular",
            "to-regular",
        ] {
            let home = crate::plat::tmp::dir("codex-recall");
            let mut a = finished(&home, (case != "from-regular").then_some(17)).await;
            let prog = home.join("launcher");
            let mut scope = launch(&prog);
            let mut first = Some(42);
            match case {
                "other-session" => a.session = "different".into(),
                "other-project" => scope.project = "new-project",
                "backwards" => first = Some(12),
                "unknown" => scope.account = None,
                "zero" => first = Some(0),
                "to-regular" => first = None,
                "edited" => {
                    let file = path(&home, &a);
                    let bytes = fs::read_to_string(&file).unwrap();
                    assert!(bytes.contains("\"floor\":17"));
                    fs::write(&file, bytes.replace("\"floor\":17", "\"floor\":1")).unwrap();
                }
                _ => {}
            }
            let mut next = Sessions::default();
            let reset = next.begin_durable(&mut a, scope, &home, first).await;
            assert_eq!(reset, case != "same", "{case}");
            assert!(next.recall_guarded() && a.session.is_empty(), "{case}");
            let expected = match case {
                "same" => Some(17),
                "unknown" | "zero" => None,
                _ => first,
            };
            assert_eq!(next.recall_floor(), expected, "{case}");
        }
    }

    #[tokio::test]
    async fn unscoped_cli_history_cannot_authorize_guarded_recall() {
        let home = crate::plat::tmp::dir("codex-cli");
        let prog = home.join("launcher");
        fs::write(&prog, "fixture").unwrap();
        let mut a = turn();
        a.settings[0].1 = "cli".into();
        let mut cli = Sessions::default();
        cli.begin_durable(&mut a, launch(&prog), &home, Some(17))
            .await;
        assert!(!cli.recall_guarded());
        complete(&mut cli, &mut a, SESSION).await;
        a.settings[0].1 = "app-server".into();
        let mut app = Sessions::default();
        assert!(
            app.begin_durable(&mut a, launch(&prog), &home, Some(42))
                .await
        );
        assert_eq!(app.recall_floor(), Some(42));
        complete(&mut app, &mut a, "second").await;
        a.settings[0].1 = "cli".into();
        let mut cli = Sessions::default();
        assert!(
            !cli.begin_durable(&mut a, launch(&prog), &home, Some(58))
                .await
        );
        assert!(cli.recall_guarded() && a.session.is_empty());
        assert_eq!(cli.recall_floor(), Some(42));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn unsafe_paths_are_never_read_as_proof_or_overwritten() {
        use crate::plat::fs::PermissionsExt;
        for case in ["link", "hardlink", "public", "linked-dir"] {
            let home = crate::plat::tmp::dir("codex-links");
            let mut a = finished(&home, None).await;
            let prog = home.join("launcher");
            let file = path(&home, &a);
            let before = fs::read(&file).unwrap();
            let other = home.join("elsewhere");
            match case {
                "link" => {
                    fs::rename(&file, &other).unwrap();
                    platform::symlink(&other, &file).unwrap();
                }
                "hardlink" => fs::hard_link(&file, &other).unwrap(),
                "public" => fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap(),
                "linked-dir" => {
                    let dir = file.parent().unwrap();
                    fs::rename(dir, &other).unwrap();
                    platform::symlink(&other, dir).unwrap();
                }
                _ => unreachable!(),
            }
            let mut next = Sessions::default();
            assert!(
                next.begin_durable(&mut a, launch(&prog), &home, None).await,
                "{case}"
            );
            complete(&mut next, &mut a, "new-session").await;
            assert_eq!(fs::read(&file).unwrap(), before, "{case}");
        }
    }
}
