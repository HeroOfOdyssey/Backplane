use super::Controller;
use crate::{
    hub::Hub,
    proc::{tokio_cmd, Kind},
    term::driver::frame_jpeg::{encode, FrameOptions},
};
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use serde_json::{json, Value};
use std::{
    collections::{hash_map::DefaultHasher, HashMap},
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{process::Child, sync::Mutex};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 800;
const LIMIT: usize = 4;
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(any(target_os = "macos", target_os = "windows"), path = "desktop.rs")]
mod platform;
use platform::Display;

type SessionMap = Mutex<HashMap<String, Arc<Mutex<Session>>>>;

#[derive(Default)]
pub(super) struct Sessions(Arc<SessionMap>);

struct Session {
    token: String,
    client: Controller,
    root: PathBuf,
    file: PathBuf,
    display: Display,
    editor: Child,
    attached: bool,
    last_refresh: Instant,
    locks: Option<EditLocks>,
    lock_lost: bool,
    _solidcraft_edit: Option<tokio::sync::OwnedRwLockWriteGuard<()>>,
    _kicad_edit: Option<tokio::sync::OwnedRwLockReadGuard<()>>,
}

/// Lease the same document lock as agents and linked mirror writers.
struct EditLocks {
    service: Arc<dyn crate::api::FarMcp>,
    holder: String,
    names: Vec<String>,
}

impl EditLocks {
    async fn acquire(hub: &Hub, names: Vec<String>) -> Result<Self, String> {
        let service = hub
            .far_mcp()
            .ok_or("Editor document locks are unavailable")?;
        let id = URL_SAFE_NO_PAD.encode(random::<18>()?);
        let lease = Self {
            service,
            holder: format!("pid:editor-stream-{id}"),
            names,
        };
        if lease.renew().await {
            Ok(lease)
        } else {
            Err("This design is already being edited".into())
        }
    }

    async fn renew(&self) -> bool {
        for name in &self.names {
            let (ok, reply) = self.service.serve("editor-stream", &self.holder, "lock_acquire",
                &json!({"name":name,"holder":self.holder,"note":"Remote editor","tryOnly":true})).await;
            if !ok || reply["held"] != true {
                return false;
            }
        }
        true
    }
}

impl Drop for EditLocks {
    fn drop(&mut self) {
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let (service, holder, names) = (
            self.service.clone(),
            self.holder.clone(),
            std::mem::take(&mut self.names),
        );
        rt.spawn(async move {
            for name in names {
                let _ = service
                    .serve(
                        "editor-stream",
                        &holder,
                        "lock_release",
                        &json!({"name":name,"holder":holder}),
                    )
                    .await;
            }
        });
    }
}

impl Session {
    fn dimensions(&self) -> Value {
        let (width, height) = self.display.dimensions();
        json!({"session": self.token, "width": width, "height": height})
    }

    fn is_running(&mut self) -> bool {
        matches!(self.editor.try_wait(), Ok(None)) && self.display.is_running()
    }

    async fn frame(&mut self, p: &Value) -> Result<Value, String> {
        if !self.is_running() {
            return Err("The editor has closed".into());
        }
        let pid = self.editor.id().ok_or("The editor has closed")?;
        let (width, height) = self.display.dimensions();
        let options = FrameOptions {
            quality: p["quality"].as_u64().unwrap_or(85).clamp(25, 95) as u8,
            max_width: p["maxWidth"]
                .as_u64()
                .unwrap_or(width.into())
                .clamp(1, width.into()) as u32,
            max_height: p["maxHeight"]
                .as_u64()
                .unwrap_or(height.into())
                .clamp(1, height.into()) as u32,
            max_bytes: p["maxBytes"]
                .as_u64()
                .unwrap_or(180_000)
                .clamp(8_192, 180_000) as usize,
        };
        let previous = p["revision"].as_str().unwrap_or("").to_owned();
        let metadata = Arc::new(std::sync::Mutex::new(None));
        let revision_data = metadata.clone();
        let capture = self.display.capture(pid, move |content, width, height| {
            let mut hash = DefaultHasher::new();
            (content, options.quality, options.max_width, options.max_height, options.max_bytes).hash(&mut hash);
            let revision = format!("{:016x}", hash.finish());
            let same = revision == previous;
            *revision_data.lock().unwrap() = Some(json!({"revision":revision,"contentRevision":format!("{content:016x}"),"width":width,"height":height}));
            same
        }).await?;
        if !self.is_running() {
            return Err("The editor has closed".into());
        }
        let mut frame = metadata
            .lock()
            .unwrap()
            .take()
            .unwrap_or_else(|| json!({"revision":"starting","width":width,"height":height}));
        if let Some((_, image)) = capture {
            frame["jpeg"] = json!(tokio::task::spawn_blocking(move || encode(
                image::DynamicImage::ImageRgb8(image),
                options
            )
            .map(|bytes| STANDARD.encode(bytes)))
            .await
            .map_err(|e| e.to_string())?
            .ok_or("Could not encode the editor frame")?);
        }
        Ok(frame)
    }

    async fn release_input(&mut self) {
        if let Some(pid) = self.editor.id() {
            self.display.release_input(pid).await;
        }
    }
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    crate::plat::fs::random(&mut bytes)
        .map_err(|e| format!("Could not create display credentials: {e}"))?;
    Ok(bytes)
}

// xdotool parses a series of subcommands. Forward only keysym arguments and never let a
// remote client insert a command name such as "exec" between synthetic input events.
fn valid_key(key: &str) -> bool {
    (key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric())
        || key
            .strip_prefix('F')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=35).contains(&n))
        || matches!(
            key,
            "BackSpace"
                | "Delete"
                | "Return"
                | "Escape"
                | "Tab"
                | "space"
                | "Up"
                | "Down"
                | "Left"
                | "Right"
                | "Page_Up"
                | "Page_Down"
                | "Home"
                | "End"
                | "Insert"
                | "minus"
                | "equal"
                | "bracketleft"
                | "bracketright"
                | "backslash"
                | "apostrophe"
                | "semicolon"
                | "comma"
                | "period"
                | "slash"
                | "grave"
                | "Control_L"
                | "Shift_L"
                | "Alt_L"
                | "Super_L"
        )
}

/// Restrict stream launch to a hub project and a real design file below its canonical checkout.
async fn target(hub: &Arc<Hub>, p: &Value) -> Result<(PathBuf, PathBuf), String> {
    let project = p["project"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("No editor project was selected")?;
    let root = {
        let model = hub.model().await;
        model
            .projects
            .iter()
            .find(|(id, prj)| {
                !prj.removed
                    && !prj.root.is_empty()
                    && (id.as_str() == project || prj.root == project)
            })
            .map(|(_, prj)| prj.root.clone())
            .ok_or("The editor project is not registered on this hub")?
    };
    let original = PathBuf::from(&root);
    let root = crate::plat::fs::canonicalize(crate::files::kicad::canonical::design_root(&root))
        .map_err(|_| "The editor project folder is unavailable")?;
    let requested = Path::new(
        p["file"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("No design file was selected")?,
    );
    let relative = requested.strip_prefix(&original).unwrap_or(requested);
    let mut file = crate::plat::fs::canonicalize(root.join(relative))
        .map_err(|_| "The design file is unavailable")?;
    if file.starts_with(&root)
        && p["editor"] == "kicad"
        && file.extension().is_some_and(|ext| ext == "kicad_pro")
    {
        let ext = if p["kind"] == "schematic" {
            "kicad_sch"
        } else {
            "kicad_pcb"
        };
        file = crate::plat::fs::canonicalize(file.with_extension(ext))
            .map_err(|_| "The selected KiCad project has no matching design file")?;
    }

    if !file.starts_with(&root) || !file.is_file() {
        return Err("The editor file must be inside the project".into());
    }
    Ok((root, file))
}

async fn editor_program(hub: &Arc<Hub>, editor: &str, file: &Path) -> Result<PathBuf, String> {
    match editor {
        "kicad" => {
            let ext = file.extension().and_then(|s| s.to_str()).unwrap_or("");
            let program = match ext {
                "kicad_pcb" => "pcbnew",
                "kicad_sch" => "eeschema",
                _ => return Err("Choose a KiCad board or schematic".into()),
            };
            let env = crate::files::kicad::ipc::runtime(hub).await;
            crate::files::kicad::open::program(&env.cli, program)
                .or_else(|| platform::kicad_program(&env.cli, program))
                .ok_or_else(|| format!("KiCad's {program} is unavailable"))
        }
        "solidcraft" if crate::solidcraft::is_cad(&file.to_string_lossy()) => {
            let runtime = crate::solidcraft::runtime::find(&hub.cfg.home);
            runtime
                .gui
                .ok_or_else(|| "SolidCraft is unavailable on the hub".into())
        }
        "solidcraft" => Err("Choose a SolidCraft design or CAD file".into()),
        _ => Err("Unknown editor".into()),
    }
}

impl Sessions {
    pub(super) async fn video_frame(
        &self,
        client: &Controller,
        token: &str,
        previous: Option<u64>,
    ) -> Result<Option<(u64, image::RgbImage)>, String> {
        let entry = self
            .0
            .lock()
            .await
            .get(token)
            .cloned()
            .ok_or("The editor session has ended")?;
        let mut session = entry.lock().await;
        if &session.client != client
            || !session.attached
            || session.lock_lost
            || !session.is_running()
        {
            return Err("Inactive editor session".into());
        }
        session.last_refresh = Instant::now();
        let pid = session.editor.id().ok_or("The editor has closed")?;
        let frame = session
            .display
            .capture(pid, move |content, _, _| Some(content) == previous)
            .await?;
        if !session.is_running() {
            return Err("The editor has closed".into());
        }
        Ok(frame)
    }

    pub(super) async fn call(
        &self,
        hub: &Arc<Hub>,
        client: Controller,
        method: &str,
        p: &Value,
    ) -> Result<Value, String> {
        let available = !crate::copy::on() && platform::available();
        if method == "editor.stream.caps" {
            let reason = if crate::copy::on() {
                "Editor streaming is unavailable on a copy"
            } else {
                platform::unavailable()
            };
            return Ok(if available {
                json!({"available":true})
            } else {
                json!({"available":false,"reason":reason})
            });
        }
        if !available {
            return Err(platform::unavailable().into());
        }
        if method == "editor.stream.start" {
            return self.open(hub, client, p).await;
        }
        let token = p["session"].as_str().ok_or("Missing editor session")?;
        let session = self
            .0
            .lock()
            .await
            .get(token)
            .cloned()
            .ok_or("The editor session has ended")?;
        let mut session = session.lock().await;
        if session.client != client {
            return Err("The editor session belongs to another connection".into());
        }
        if session.lock_lost && method != "editor.stream.stop" {
            return Err("The editor lost its lock on this design".into());
        }
        if !session.attached && method != "editor.stream.stop" {
            return Err("The editor view is closed".into());
        }
        session.last_refresh = Instant::now();
        match method {
            "editor.stream.frame" => session.frame(p).await,
            "editor.stream.input" => {
                if !session.is_running() {
                    return Err("The editor has closed".into());
                }
                let pid = session.editor.id().ok_or("The editor has closed")?;
                session.display.input(pid, p).await?;
                Ok(json!({}))
            }
            "editor.stream.stop" => {
                session.release_input().await;
                session.attached = false;
                // Leave the editor available for reopening. Closing this view must preserve unsaved work.
                Ok(json!({}))
            }
            _ => Err("Unknown editor stream operation".into()),
        }
    }

    async fn open(&self, hub: &Arc<Hub>, client: Controller, p: &Value) -> Result<Value, String> {
        let editor = p["editor"].as_str().ok_or("No editor was selected")?;
        let (root, file) = target(hub, p).await?;
        let program = editor_program(hub, editor, &file).await?;
        let mut sessions = self.0.lock().await;
        sessions.retain(|_, session| session.try_lock().map_or(true, |mut s| s.is_running()));
        for session in sessions.values() {
            let mut session = session.lock().await;
            if session.file != file || session.root != root {
                continue;
            }
            if session.client == client
                || (session.client.same_origin(&client)
                    && p["session"].as_str() == Some(session.token.as_str()))
            {
                if session.client != client {
                    session.release_input().await;
                }
                session.client = client;
                session.attached = true;
                session.last_refresh = Instant::now();
                return Ok(session.dimensions());
            }
            return Err("This editor is already open in another session".into());
        }
        if sessions.len() >= LIMIT {
            return Err("Close an editor window before starting another stream".into());
        }

        let solidcraft_edit = if editor == "solidcraft" {
            Some(
                crate::solidcraft::remote::try_stream_edit(&root)
                    .ok_or("This SolidCraft project is being saved or edited elsewhere")?,
            )
        } else {
            None
        };
        let mut locks = None;
        let mut kicad_edit = None;
        let kicad_pro = if editor == "kicad" {
            let pro = crate::files::kicad::ipc::pro_of(&file.to_string_lossy());
            if !pro.is_empty() {
                kicad_edit = Some(
                    crate::files::kicad::open::try_stream(&pro)
                        .ok_or("Close the existing KiCad editor before starting a stream")?,
                );
            }
            if !pro.is_empty() && crate::files::kicad::embed::is_session_live(&pro) {
                return Err("Close the existing KiCad editor before starting a stream".into());
            }
            if crate::files::kicad::open::detached_open(&pro)
                .is_some_and(|(_, opened)| Path::new(&opened) == file)
            {
                return Err("This design is already open in KiCad".into());
            }
            use crate::files::kicad::{canonical, remote};
            let document_lock = canonical::doc_lock(&file.to_string_lossy());
            let names = if file.extension().is_some_and(|ext| ext == "kicad_sch") {
                // Schematic edits can save multiple sheets together. Protect every sheet in the
                // project, including the selected document if it was skipped by the mirror scan.
                let mut names = remote::doc_locks(&root).await;
                names.retain(|name| name.contains("-sch-"));
                names.push(document_lock);
                names.sort();
                names.dedup();
                names
            } else {
                vec![document_lock]
            };
            locks = Some(EditLocks::acquire(hub, names).await?);
            pro
        } else {
            if crate::solidcraft::embed::is_live(&root.to_string_lossy())
                || crate::solidcraft::embed::is_starting(&root.to_string_lossy())
            {
                return Err("Close the existing SolidCraft editor before starting a stream".into());
            }
            String::new()
        };
        let token = URL_SAFE_NO_PAD.encode(random::<24>()?);
        let display = Display::start(&hub.cfg.home).await?;
        let mut command = tokio_cmd(Kind::Local, &program);
        display.env(&mut command);
        command
            .current_dir(&root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .env_remove("SOLIDCRAFT_CONTROL_PORT")
            .env_remove("SOLIDCRAFT_CONTROL_TOKEN");
        if editor == "solidcraft" {
            let settings = display.scratch().join("solidcraft");
            crate::solidcraft::embed::seed_settings(&settings)?;
            command
                .envs(crate::solidcraft::embed::data_env(&settings))
                .arg("--new-instance");
        } else {
            let config = display.scratch().join("config");
            crate::files::kicad::embed::seed_stock_config(&config)?;
            command
                .env("XDG_CONFIG_HOME", &config)
                .env("KICAD_CONFIG_HOME", config.join("kicad"));
        }
        command.arg(&file);
        let editor = command
            .spawn()
            .map_err(|e| format!("Could not start the editor: {e}"))?;
        if let Some(pid) = editor.id().filter(|_| !kicad_pro.is_empty()) {
            crate::files::kicad::open::note_detached(&kicad_pro, pid, &file.to_string_lossy());
        }
        let session = Session {
            token: token.clone(),
            client,
            root,
            file,
            display,
            editor,
            attached: true,
            last_refresh: Instant::now(),
            locks,
            lock_lost: false,
            _solidcraft_edit: solidcraft_edit,
            _kicad_edit: kicad_edit,
        };
        let result = session.dimensions();
        let session = Arc::new(Mutex::new(session));
        sessions.insert(token.clone(), session.clone());
        let sessions = Arc::downgrade(&self.0);
        let session = Arc::downgrade(&session);
        tokio::spawn(async move {
            let mut last_renewal = Instant::now();
            loop {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let Some(session) = session.upgrade() else {
                    return;
                };
                let live = {
                    let mut session = session.lock().await;
                    if session.last_refresh.elapsed() > Duration::from_secs(5) {
                        session.release_input().await;
                    }
                    let live = session.is_running();
                    if live && last_renewal.elapsed() >= Duration::from_secs(20) {
                        last_renewal = Instant::now();
                        if let Some(locks) = &session.locks {
                            session.lock_lost = !locks.renew().await;
                        }
                    }
                    live
                };
                if !live {
                    if let Some(sessions) = sessions.upgrade() {
                        sessions.lock().await.remove(&token);
                    }
                    return;
                }
            }
        });
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_stream_keys_cannot_insert_xdotool_subcommands() {
        for bad in ["exec", "type", "click", "--", "ctrl+alt+t", ""] {
            assert!(!valid_key(bad));
        }
        for key in ["Control_L", "F12", "Return", "a", "slash"] {
            assert!(valid_key(key));
        }
    }

    #[test]
    fn editor_stream_edit_guards_exclude_competing_writers() {
        use crate::files::kicad::open;
        use crate::solidcraft::remote;
        let root = Path::new("/editor-stream-guard-test");
        let pro = "/editor-stream-guard-test/sample.kicad_pro";
        let board = open::try_stream(pro).unwrap();
        let schematic = open::try_stream(pro).unwrap();
        assert!(open::guard_native_launch(pro).is_err());
        drop((board, schematic));
        let native = open::guard_native_launch(pro).unwrap();
        assert!(open::try_stream(pro).is_none());
        drop(native);

        let stream = remote::try_stream_edit(root).unwrap();
        assert!(remote::while_not_streaming(root).is_none());
        drop(stream);
        let push = remote::while_not_streaming(root).unwrap();
        let launch = remote::while_not_streaming(root).unwrap();
        assert!(remote::try_stream_edit(root).is_none());
        drop((push, launch));
        assert!(remote::try_stream_edit(root).is_some());
    }
}
