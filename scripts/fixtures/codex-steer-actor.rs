// Stand-ins for check-codex-driver.py only. Exercise the real actor extension
// with a scripted world, journal and stdin. No runtime, filesystem or service.
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        Arc, Mutex,
    },
    time::Instant,
};
type Log = Arc<Mutex<Vec<Value>>>;
fn now_s() -> u64 {
    1
}
fn hub_id(_: &str, _: u64, _: u64) -> String {
    "event".into()
}
enum Cmd {
    Bound(Box<Cmd>, String),
    Steer {},
}
#[derive(Default, Clone)]
struct Host {
    user_home: String,
    home: std::path::PathBuf,
    kistack: Option<String>,
}
#[derive(Default)]
struct Hub {
    cfg: Host,
    fail: bool,
    log: Log,
}
impl Hub {
    async fn commit_many(&self, ev: &[Value]) -> Result<u64, ()> {
        if self.fail {
            return Err(());
        }
        self.log.lock().unwrap().extend_from_slice(ev);
        Ok(1)
    }
}
mod world {
    #[derive(Clone, Default)]
    pub struct T {
        pub project: String,
        pub model: String,
        pub turn: String,
        pub runtime: String,
        pub session: String,
        pub interaction: String,
        pub provider: String,
        pub deleted: bool,
        pub archived: bool,
    }
}
#[derive(Default)]
struct World {
    threads: HashMap<String, world::T>,
    roots: HashMap<String, String>,
    login: String,
    preferences: HashMap<String, String>,
}
impl World {
    fn bot(&self, _: &str) -> &str {
        "bot"
    }
    fn cwd(&self, _: &str) -> String {
        "/fixture".into()
    }
    fn setting(&self, key: &str) -> std::borrow::Cow<'_, str> {
        std::borrow::Cow::Borrowed(self.preferences.get(key).unwrap_or(&self.login))
    }
}
#[derive(Default)]
struct Agents {
    host: Host,
    hub: Hub,
    w: World,
    gen: String,
    stopped: AtomicBool,
}
impl Agents {
    fn steer_gen(&self, _: &str) -> Option<String> { Some(self.gen.clone()) }
    fn gen_of(&self, _: &str) -> Option<String> {
        Some(self.gen.clone())
    }
    fn seq(&self) -> u64 {
        1
    }
    fn recall_on(&self, _: &str) -> bool {
        false
    }
    async fn world(&self) -> &World {
        &self.w
    }
}
mod sandbox {
    pub type Policy = String;
    #[derive(Default)]
    pub struct Selection {
        pub project: String,
        pub root: String,
        pub policy: Policy,
    }
    pub mod policy {
        pub fn resolve(get: &dyn Fn(&str) -> String, _: &str, _: &std::path::Path) -> String {
            get("sandbox")
        }
    }
}
mod tokio {
    pub mod task {
        pub async fn spawn_blocking<T>(f: impl FnOnce() -> T) -> Result<T, ()> {
            Ok(f())
        }
    }
}
mod skills {
    pub fn index(_: &(), _: &str) {}
    pub fn env_from(_: &str, _: &std::path::Path, _: Option<&str>) {}
    pub fn for_thread(_: &(), _: &str, _: &str, _: &str, _: &str) {}
    pub fn prepare(t: &str, _: &(), _: &str, _: bool) -> String {
        t.into()
    }
}
#[derive(Default)]
struct Ends(u64);
impl Ends {
    fn stop_gen(&self) -> u64 {
        self.0
    }
}
struct Input(Log, bool);
impl Input {
    fn try_send(&self, s: String) -> Result<(), ()> {
        if self.1 {
            return Err(());
        }
        self.0.lock().unwrap().push(serde_json::from_str(&s).unwrap());
        Ok(())
    }
}
struct Live {
    person: bool,
    input: Input,
}
#[derive(Default)]
struct Cx {
    running: bool,
}
#[derive(Default)]
struct Actor {
    ag: Agents,
    th: String,
    prov: String,
    person: bool,
    cx: Cx,
    interrupt_deadline: Option<Instant>,
    rpc_scope: Option<codex_steer::Scope>,
    rpc_target: Option<String>,
    driver: Option<Box<dyn providers::Driver>>,
    live_proc: Option<Live>,
    hist_ends: Ends,
}
impl Actor {
    async fn commit(&mut self, ev: Vec<Value>) {
        self.ag.hub.commit_many(&ev).await.unwrap();
    }
}

#[test]
fn actor_commits_before_write_and_reconciles_without_replaying() {
    use std::future::Future;
    use std::task::{Context, Poll, Waker};
    fn run(f: impl Future<Output = ()> + Send) {
        assert!(matches!(
            std::pin::pin!(f).poll(&mut Context::from_waker(Waker::noop())),
            Poll::Ready(())
        ));
    }
    run(async {
        for case in [
            "ack",
            "busy",
            "switch",
            "cancel",
            "store",
            "pipe",
            "login",
            "launch-login",
            "launch-epoch",
            "launch-default",
            "launch-project",
            "launch-policy",
            "launch-box-project",
            "launch-box-root",
            "launch-box-unchanged",
            "launch-agent",
            "launch-fallback-source",
            "launch-fallback-destination",
            "launch-fallback",
            "launch-machine",
            "launch-renewed",
            "effort",
            "speed",
            "runtime",
            "session",
            "workspace",
            "disconnect",
        ] {
            let mut a = Actor::default();
            a.th = "thread".into();
            a.prov = "codex".into();
            a.cx.running = true;
            let gen = "codex-rpc-1".to_owned();
            a.ag.gen = gen.clone();
            let t = world::T {
                turn: "running".into(),
                provider: "codex".into(),
                session: "s".into(),
                ..Default::default()
            };
            a.ag.w.threads.insert(a.th.clone(), t.clone());
            let cmd = a.ag.for_running_turn(&a.th, Cmd::Steer {}).await;
            let Cmd::Bound(_, target) = cmd else {
                panic!("unbound steer")
            };
            a.rpc_target = Some(target);
            let mut chosen = "";
            let mut routed = None;
            if case.starts_with("launch-") {
                chosen = "first";
                routed = Some(("first".to_owned(), 5));
                let id = if case == "launch-login" { "other" } else { "first" };
                let epoch = if case == "launch-epoch" { 6 } else { 5 };
                a.ag.w
                    .preferences
                    .insert("account".into(), json!({"id":id, "epoch":epoch}).to_string());
                if case == "launch-default" {
                    chosen = "";
                    routed = None;
                }
                if case.starts_with("launch-fallback") || case == "launch-machine" {
                    let from = if case == "launch-fallback-source" {
                        "elsewhere"
                    } else {
                        "first"
                    };
                    let fallback = if case == "launch-machine" { "" } else { "second" };
                    let info = json!({"id":fallback, "from":from, "epoch":9, "session":"previous"});
                    a.ag.w.preferences.insert("fallback".into(), info.to_string());
                    if case == "launch-machine" {
                        routed = None;
                    } else if case != "launch-fallback-destination" {
                        routed = Some(("second".to_owned(), 9));
                    }
                }
            }
            let root = if case == "launch-project" {
                "/old-project"
            } else {
                ""
            };
            let bot = if case == "launch-agent" { "another" } else { "bot" };
            // The OS launcher already saw the initial policy. Simulate a
            // settings change before the actor registers that launch.
            let mut selection = sandbox::Selection::default();
            if case == "launch-box-root" {
                selection.root = "/elsewhere".into();
            }
            if case == "launch-box-project" {
                selection.project = "other".into();
            }
            if case == "launch-box-unchanged" {
                selection.policy = "new".into();
            }
            if matches!(case, "launch-policy" | "launch-box-unchanged") {
                a.ag.w.preferences.insert("sandbox".into(), "new".into());
            }
            a.rpc_scope = Some(
                a.rpc_snapshot(&a.ag.w, &t, "/fixture", gen.clone(), String::new(), ("", ""))
                    .at_launch(root, bot, chosen, routed.as_ref(), &selection, false),
            );
            let log = a.ag.hub.log.clone();
            a.live_proc = Some(Live {
                person: false,
                input: Input(log.clone(), case == "pipe"),
            });
            let input = providers::TurnIn {
                gen,
                settings: vec![("codex.transport".into(), "app-server".into())],
                runtime: "approval-required".into(),
                cwd: "/fixture".into(),
                ..Default::default()
            };
            let mut d =
                providers::codex::for_turn("codex", &input, Box::new(providers::codex::CodexDriver::new()));
            d.prepare(&input).unwrap();
            d.start(&input);
            d.on_line(&json!({"id":1,"result":{"userAgent":"mock/0.180.0"}}));
            d.on_line(&json!({"id":2,"result":{"thread":{"id":"s","status":{"type":"idle"}},
                "cwd":"/fixture","approvalPolicy":"on-request","sandbox":{"type":"readOnly","networkAccess":false}}}));
            d.on_line(&json!({"id":3,"result":{"turn":{"id":"x"}}}));
            a.driver = Some(d);
            match case {
                "switch" => a.ag.gen.push('2'),
                "cancel" => a.hist_ends.0 += 1,
                "store" => a.ag.hub.fail = true,
                "login" => a.ag.w.login = "other".into(),
                "effort" | "speed" => {
                    a.ag.w
                        .preferences
                        .insert(format!("{case}.thread"), "changed".into());
                }
                "runtime" => a.ag.w.threads.get_mut("thread").unwrap().runtime = "other".into(),
                "session" => a.ag.w.threads.get_mut("thread").unwrap().session = "other".into(),
                "workspace" => {
                    a.ag.w.roots.insert("".into(), "/other".into());
                }
                _ => {}
            }
            let r = a
                .native_steer("follow".into(), vec![json!({"$":"MessagePosted"})])
                .await;
            let events = log.lock().unwrap().clone();
            if case == "store" {
                assert!(r.is_err() && events.is_empty());
                continue;
            }
            r.unwrap();
            assert_eq!(events[0]["$"], "MessagePosted");
            if case == "busy" {
                assert_eq!(events[2]["method"], "turn/steer");
                a.native_steer("second".into(), vec![]).await.unwrap();
                let ack = json!({"id":events[2]["id"],"result":{"turnId":"x"}});
                let r = a.driver.as_mut().unwrap().on_line(&ack);
                a.commit(vec![a.steer_event(&r.shapes[0])]).await;
                a.native_steer("third".into(), vec![]).await.unwrap();
                a.finish_steers().await;
                let events = log.lock().unwrap();
                assert_eq!(events.len(), 9);
                for (index, number, tone) in [
                    (1, 1, "info"),
                    (3, 2, "info"),
                    (4, 2, "warn"),
                    (5, 1, "info"),
                    (6, 3, "info"),
                    (8, 3, "warn"),
                ] {
                    assert!(events[index]["summary"]
                        .as_str()
                        .unwrap()
                        .starts_with(&format!("Follow-up {number} · ")));
                    assert_eq!(events[index]["tone"], tone);
                }
                assert_eq!(events[7]["method"], "turn/steer");
                assert_ne!(events[7]["id"], events[2]["id"]);
            } else if matches!(
                case,
                "ack"
                    | "disconnect"
                    | "launch-fallback"
                    | "launch-machine"
                    | "launch-renewed"
                    | "launch-box-unchanged"
            ) {
                assert_eq!(events[2]["method"], "turn/steer");
                let ack = json!({"id":events[2]["id"],"result":{"turnId":"x"}});
                if case != "disconnect" {
                    let r = a.driver.as_mut().unwrap().on_line(&ack);
                    a.commit(vec![a.steer_event(&r.shapes[0])]).await;
                }
                a.finish_steers().await;
                a.finish_steers().await;
                assert!(a.driver.as_mut().unwrap().on_line(&ack).shapes.is_empty());
                let log = log.lock().unwrap();
                assert_eq!(log.len(), 4);
                assert_eq!(log[3]["tone"], if case == "disconnect" { "warn" } else { "info" });
            } else {
                assert_eq!(events.len(), 3, "{case}");
                assert_eq!(events[2]["tone"], "warn", "{case}");
                assert!(events.iter().all(|e| e.get("method").is_none()));
            }
        }
    });
}
