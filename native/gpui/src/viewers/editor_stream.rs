//! Desktop viewer for an editor owned by the connected hub.
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use gpui::{prelude::*, *};
use serde_json::{Value, json};

use super::{
    stream_controls::{self, StreamApp},
    stream_policy::StreamPolicy,
};
use crate::{
    Backplane,
    hub::{self, Command},
    i18n::trs,
    theme,
};

const TAG: u64 = 0x6573;
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const START_TIMEOUT: Duration = Duration::from_secs(30);

fn request(hub: &tokio::sync::mpsc::Sender<Command>, verb: &str, args: Value) -> Option<u64> {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = TAG << 48 | SEQ.fetch_add(1, Ordering::Relaxed);
    hub.try_send(Command::Ask(format!("editor.stream.{verb}"), args, id))
        .ok()?;
    Some(id)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Target {
    pub app: StreamApp,
    pub project: String,
    pub file: String,
    pub link: Option<String>,
    pub kind: &'static str,
}

struct Pending {
    id: u64,
    since: Instant,
    start: bool,
}

pub(crate) struct EditorStream {
    pub target: Target,
    session: Option<String>,
    revision: Value,
    content_revision: Value,
    wake: async_channel::Sender<()>,
    pending: Option<Pending>,
    policy: StreamPolicy,
    video: super::video::Motion,
    hub: tokio::sync::mpsc::Sender<Command>,
    focus: FocusHandle,
    bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    visible: bool,
    blur: Option<Subscription>,
    last_request: Option<Instant>,
    last_motion: Option<Instant>,
    image: Option<Arc<RenderImage>>,
    image_drawn: bool,
    retired: Vec<Arc<RenderImage>>,
    pressed: HashSet<String>,
    buttons: HashSet<u8>,
    error: Option<String>,
    light: bool,
}

impl EditorStream {
    fn new(
        target: Target,
        session: Option<String>,
        hub: tokio::sync::mpsc::Sender<Command>,
        light: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        let (wake, wake_rx) = async_channel::bounded(1);
        let mut this = Self {
            target,
            hub,
            light,
            session,
            revision: Value::Null,
            content_revision: Value::Null,
            pending: None,
            wake,
            policy: Default::default(),
            video: Default::default(),
            focus: cx.focus_handle(),
            bounds: Default::default(),
            visible: true,
            blur: None,
            last_request: None,
            last_motion: None,
            image: None,
            image_drawn: false,
            retired: vec![],
            pressed: Default::default(),
            buttons: Default::default(),
            error: None,
        };
        this.start();
        cx.spawn(async move |weak, cx| {
            while let Ok(delay) = weak.update(cx, |this, cx| this.poll(cx)) {
                use futures_util::future::{Either, select};
                let signal = std::pin::pin!(wake_rx.recv());
                if let Some(delay) = delay {
                    let timer = std::pin::pin!(cx.background_executor().timer(delay));
                    if matches!(select(signal, timer).await, Either::Left((Err(_), _))) {
                        break;
                    }
                } else if signal.await.is_err() {
                    break;
                }
            }
        })
        .detach();
        this
    }

    fn start(&mut self) {
        self.video.stop();
        let editor = match self.target.app {
            StreamApp::KiCad => "kicad",
            StreamApp::SolidCraft => "solidcraft",
            StreamApp::Browser => return,
        };
        let args = json!({"editor":editor,"project":self.target.project,"file":self.target.file,"session":self.session,"link": self.target.link,"kind":self.target.kind});
        self.error = None;
        self.wake();
        self.pending = request(&self.hub, "start", args).map(|id| Pending {
            id,
            since: Instant::now(),
            start: true,
        });
        if self.pending.is_none() {
            self.error = Some(trs("Could not reach the hub."));
        }
    }

    fn poll(&mut self, cx: &mut Context<Self>) -> Option<Duration> {
        let now = Instant::now();
        if self.error.is_some() {
            self.video.stop();
            return None;
        }
        let prefs = stream_controls::preferences(self.target.app, cx);
        if self.visible && !self.pending.as_ref().is_some_and(|p| p.start) {
            if let Some(session) = self.session.as_ref() {
                let wake = self.wake.clone();
                let target = json!({"session":session,"link":self.target.link});
                if let super::video::Frame::Live(image) = self.video.tick(
                    &self.hub,
                    target,
                    prefs.limits(),
                    self.policy.in_motion(now),
                    move || {
                        let _ = wake.try_send(());
                    },
                ) {
                    // Discard an outstanding snapshot and force a fresh, sharp one after motion.
                    self.pending = None;
                    self.revision = Value::Null;
                    self.content_revision = Value::Null;
                    self.last_request = None;
                    if let Some(image) = image {
                        self.show(image, cx);
                    }
                    return Some(Duration::from_millis(150));
                }
            }
        }
        if let Some(p) = &self.pending {
            let starting = p.start;
            let limit = if starting {
                START_TIMEOUT
            } else {
                FRAME_TIMEOUT
            };
            if let Some(wait) = limit.checked_sub(p.since.elapsed()) {
                return Some(wait);
            }
            self.pending = None;
            self.policy.failed();
            if starting {
                self.error = Some(trs("The hub did not start the editor."));
                cx.notify();
                return None;
            }
        }
        let session = self.session.as_ref()?;
        let plan = self.policy.next(&prefs, self.visible, now)?;
        if let Some(wait) = self
            .last_request
            .and_then(|at| plan.interval.checked_sub(now.duration_since(at)))
        {
            return Some(wait);
        }
        let max_bytes =
            (u64::from(plan.max_kbps) * plan.interval.as_millis() as u64 / 8).clamp(4_096, 180_000);
        let args = json!({"session":session,"revision":self.revision,"quality":plan.jpeg_quality,
                         "maxWidth":plan.max_width,"maxHeight":plan.max_height,"maxBytes":max_bytes,"link":self.target.link});
        self.last_request = Some(now);
        self.pending = request(&self.hub, "frame", args).map(|id| Pending {
            id,
            since: now,
            start: false,
        });
        Some(if self.pending.is_some() {
            FRAME_TIMEOUT
        } else {
            plan.interval
        })
    }

    fn wake(&self) {
        let _ = self.wake.try_send(());
    }

    fn answer(&mut self, id: u64, reply: &Value, cx: &mut Context<Self>) -> bool {
        if !self.pending.as_ref().is_some_and(|p| p.id == id) {
            return false;
        }
        let elapsed = self.pending.take().unwrap().since.elapsed();
        self.wake();
        if reply["ok"] != true {
            self.error = Some(hub::rpc_error(reply));
            self.policy.failed();
            cx.notify();
            return true;
        }
        let result = reply.get("result").unwrap_or(reply);
        if let Some(session) = result["session"].as_str() {
            self.session = Some(session.to_owned());
            self.revision = Value::Null;
            self.content_revision = Value::Null;
            self.last_request = None;
            return true;
        }
        let jpeg = result["jpeg"]
            .as_str()
            .and_then(|s| STANDARD.decode(s).ok());
        let content_revision = result.get("contentRevision").unwrap_or(&result["revision"]);
        let changed =
            !self.content_revision.is_null() && content_revision != &self.content_revision;
        self.content_revision = content_revision.clone();
        self.policy.received(
            Instant::now(),
            elapsed,
            jpeg.as_ref().map_or(0, Vec::len),
            changed,
        );
        if let Some(image) = jpeg.as_deref().and_then(super::browser::decode_jpeg) {
            self.revision = result["revision"].clone();
            self.show(image, cx);
        }
        true
    }

    fn show(&mut self, image: Arc<RenderImage>, cx: &mut Context<Self>) {
        let prev = self.image.replace(image);
        if std::mem::take(&mut self.image_drawn) {
            self.retired.extend(prev);
        }
        cx.notify();
    }

    fn input(&mut self, mut args: Value) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        args["session"] = json!(session);
        args["link"] = json!(self.target.link);
        self.policy.interact(Instant::now());
        self.wake();
        // A pointer move can be replaced by the next one. Key and button
        // transitions are issued in order by the hub command channel.
        let _ = self.hub.try_send(Command::Rpc(
            "editor.stream.input".into(),
            crate::screens::settings::Secret(args),
            "editor-stream-input",
        ));
    }

    fn coords(&self, p: Point<Pixels>, clamp: bool) -> Option<(f32, f32)> {
        let b = (*self.bounds.lock().ok()?)?;
        let image = self.image.as_ref()?.size(0);
        pointer_in_image(
            (f32::from(p.x - b.origin.x), f32::from(p.y - b.origin.y)),
            (f32::from(b.size.width), f32::from(b.size.height)),
            (image.width.0 as f32, image.height.0 as f32),
            clamp,
        )
    }

    fn mouse(&mut self, kind: &str, pos: Point<Pixels>, button: u8) {
        let up = kind == "up";
        let Some((x, y)) = self.coords(pos, up || !self.buttons.is_empty()) else {
            return;
        };
        if up && !self.buttons.remove(&button) {
            return;
        }
        if kind == "down" {
            self.buttons.insert(button);
        }
        self.input(json!({"kind":kind,"button":button,"x":x,"y":y}));
    }

    fn modifiers(&mut self, modifiers: Modifiers) {
        for (on, key) in [
            (modifiers.control, "Control_L"),
            (modifiers.shift, "Shift_L"),
            (modifiers.alt, "Alt_L"),
            (modifiers.platform, "Super_L"),
        ] {
            self.key_transition(key, on);
        }
    }

    fn key_transition(&mut self, key: &str, down: bool) {
        let changed = if down {
            self.pressed.insert(key.to_owned())
        } else {
            self.pressed.remove(key)
        };
        if changed {
            self.input(json!({"kind":if down {"keyDown"} else {"keyUp"},"key":key}));
        }
    }

    fn release_input(&mut self) {
        for key in std::mem::take(&mut self.pressed) {
            self.input(json!({"kind":"keyUp","key":key}));
        }
        for button in std::mem::take(&mut self.buttons) {
            self.input(json!({"kind":"up","button":button}));
        }
    }

    fn stop(&mut self, window: &mut Window) -> Option<String> {
        self.video.stop();
        self.release_input();
        let session = self.session.take();
        if let Some(session) = &session {
            request(
                &self.hub,
                "stop",
                json!({"session":session,"link":self.target.link}),
            );
        }
        for image in self.retired.drain(..).chain(self.image.take()) {
            let _ = window.drop_image(image);
        }
        session
    }
}

fn pointer_in_image(
    (px, py): (f32, f32),
    (w, h): (f32, f32),
    (iw, ih): (f32, f32),
    clamp: bool,
) -> Option<(f32, f32)> {
    if iw <= 0.0 || ih <= 0.0 {
        return None;
    }
    let scale = (w / iw).min(h / ih);
    if scale <= 0.0 {
        return None;
    }
    let (dw, dh) = (iw * scale, ih * scale);
    let x = (px - (w - dw) * 0.5) / dw;
    let y = (py - (h - dh) * 0.5) / dh;
    (clamp || ((0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y)))
        .then(|| (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0)))
}

/// Convert GPUI physical key names to X11 keysyms.
fn keysym(key: &str) -> Option<&str> {
    Some(match key {
        "backspace" => "BackSpace",
        "delete" => "Delete",
        "enter" => "Return",
        "escape" => "Escape",
        "tab" => "Tab",
        "space" => "space",
        "up" => "Up",
        "down" => "Down",
        "left" => "Left",
        "right" => "Right",
        "pageup" => "Page_Up",
        "pagedown" => "Page_Down",
        "home" => "Home",
        "end" => "End",
        "insert" => "Insert",
        "f12" => "F12",
        "f11" => "F11",
        "f10" => "F10",
        "f9" => "F9",
        "f8" => "F8",
        "f7" => "F7",
        "f6" => "F6",
        "f5" => "F5",
        "f4" => "F4",
        "f3" => "F3",
        "f2" => "F2",
        "f1" => "F1",
        "-" => "minus",
        "=" => "equal",
        "[" => "bracketleft",
        "]" => "bracketright",
        "\\" => "backslash",
        "'" => "apostrophe",
        ";" => "semicolon",
        "," => "comma",
        "." => "period",
        "/" => "slash",
        "`" => "grave",
        key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => key,
        _ => return None,
    })
}

impl Render for EditorStream {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.wake();
        if self.blur.is_none() {
            let focus = self.focus.clone();
            self.blur = Some(cx.on_blur(&focus, window, |this, _, _| this.release_input()));
        }
        for image in self.retired.drain(..) {
            let _ = window.drop_image(image);
        }
        if !self.focus.is_focused(window) {
            self.release_input();
        }
        let bounds = self.bounds.clone();
        let mut pane = div()
            .id("editor-stream")
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(theme::color(self.light, "bg"))
            .track_focus(&self.focus)
            .key_context("Viewer")
            .child(
                canvas(
                    move |b, _, _| {
                        *bounds.lock().unwrap() = Some(b);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            );
        if let Some(error) = &self.error {
            pane = pane.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .items_center()
                    .gap_2()
                    .child(error.clone())
                    .child(
                        div()
                            .id("editor-stream-retry")
                            .cursor_pointer()
                            .child(trs("Try again"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.start();
                                cx.notify();
                            })),
                    ),
            );
        } else if let Some(image) = &self.image {
            self.image_drawn = true;
            pane = pane.child(
                img(image.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            );
        } else {
            pane = pane.child(
                div()
                    .size_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(trs("Opening editor…")),
            );
        }
        for (button, number) in [
            (MouseButton::Left, 1),
            (MouseButton::Middle, 2),
            (MouseButton::Right, 3),
        ] {
            pane = pane
                .on_mouse_down(
                    button,
                    cx.listener(move |this, event: &MouseDownEvent, window, _| {
                        window.focus(&this.focus);
                        this.modifiers(event.modifiers);
                        this.mouse("down", event.position, number);
                    }),
                )
                .on_mouse_up(
                    button,
                    cx.listener(move |this, event: &MouseUpEvent, _, _| {
                        this.mouse("up", event.position, number)
                    }),
                )
                .on_mouse_up_out(
                    button,
                    cx.listener(move |this, event: &MouseUpEvent, _, _| {
                        this.mouse("up", event.position, number)
                    }),
                );
        }
        pane.on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, _| {
            if this
                .last_motion
                .is_some_and(|at| at.elapsed() < Duration::from_millis(16))
            {
                return;
            }
            this.last_motion = Some(Instant::now());
            this.mouse("move", event.position, 0);
        }))
        .on_scroll_wheel(cx.listener(|this, event: &ScrollWheelEvent, _, _| {
            let Some((x, y)) = this.coords(event.position, false) else {
                return;
            };
            let delta = match event.delta {
                ScrollDelta::Pixels(p) => -f32::from(p.y) / 40.0,
                ScrollDelta::Lines(l) => -l.y,
            };
            this.input(json!({"kind":"scroll","x":x,"y":y,"delta":delta}));
        }))
        .on_modifiers_changed(
            cx.listener(|this, event: &ModifiersChangedEvent, window, _| {
                if this.focus.is_focused(window) {
                    this.modifiers(event.modifiers);
                }
            }),
        )
        .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
            if let Some(key) = keysym(&event.keystroke.key) {
                this.modifiers(event.keystroke.modifiers);
                this.key_transition(key, true);
                cx.stop_propagation();
            }
        }))
        .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| {
            if let Some(key) = keysym(&event.keystroke.key) {
                this.key_transition(key, false);
                this.modifiers(event.keystroke.modifiers);
                cx.stop_propagation();
            }
        }))
    }
}

#[derive(Default)]
pub(crate) struct State {
    address: Option<String>,
    link: Option<String>,
    caps: Option<u64>,
    available: bool,
    wanted: Option<(String, StreamApp)>,
    page: Option<Entity<EditorStream>>,
    parked: VecDeque<(Target, String)>,
    canceled_starts: VecDeque<(u64, Target)>,
}

impl State {
    fn park(&mut self, target: Target, session: String) {
        self.parked.retain(|(parked, _)| parked != &target);
        if self.parked.len() == 24 {
            self.parked.pop_front();
        }
        self.parked.push_back((target, session));
    }
}

pub(crate) struct Offer {
    target: Target,
    thread: String,
    native: bool,
}

impl Offer {
    fn find(this: &Backplane, open: &str) -> Option<Self> {
        use crate::screens::{attach::raw_id, viewer};
        let thread = &this.data["thread"];
        let id = thread["id"].as_str()?;
        let viewer_data = &thread["viewer"];
        if thread["diff"].is_object() || viewer::is_altium(viewer_data) {
            return None;
        }
        let project = crate::keys::project_of(&this.data, raw_id(id));
        if project.is_empty() {
            return None;
        }
        let link = project.split_once('~').map(|(link, _)| link.to_owned());
        let (app, file) = match open {
            "board" | "schematic" | "3d"
                if viewer::edit_design(viewer_data, open)
                    && viewer::editor_page(open, viewer_data, false) =>
            {
                (
                    StreamApp::KiCad,
                    super::kicad_pane::project_of(&viewer::shown_key(viewer_data))?,
                )
            }
            "mech" => (
                StreamApp::SolidCraft,
                super::solidcraft_pane::mech_target(&this.data, thread)?.1,
            ),
            _ => return None,
        };
        let file_supported = if app == StreamApp::KiCad {
            std::path::Path::new(&file)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| matches!(ext, "kicad_pcb" | "kicad_sch" | "kicad_pro"))
        } else {
            super::solidcraft_pane::is_cad_file(&file)
        };
        if !file_supported {
            return None;
        }
        Some(Self {
            target: Target {
                app,
                project,
                file,
                link,
                kind: match open {
                    "board" => "board",
                    "schematic" => "schematic",
                    "3d" => "3d",
                    _ => "mech",
                },
            },
            thread: id.into(),
            native: super::kicad_pane::can_embed(
                this.screens
                    .attacher
                    .target
                    .as_ref()
                    .map(|t| t.addr.as_str()),
                thread,
            ),
        })
    }
}

impl Backplane {
    pub(crate) fn editor_stream_answer(
        &mut self,
        id: u64,
        reply: &Value,
        cx: &mut Context<Self>,
    ) -> bool {
        if id >> 48 != TAG {
            return false;
        }
        let state = &mut self.screens.editor_stream;
        if state.caps == Some(id) {
            state.caps = None;
            state.available =
                reply["ok"] == true && reply.get("result").unwrap_or(reply)["available"] == true;
            self.screens.parts.notify(Self::viewer_part, cx);
            cx.notify();
        } else if state
            .page
            .clone()
            .is_some_and(|page| page.update(cx, |page, cx| page.answer(id, reply, cx)))
        {
            // The visible page consumed the response.
        } else if let Some(index) = state
            .canceled_starts
            .iter()
            .position(|(request, _)| *request == id)
        {
            let (_, target) = state.canceled_starts.remove(index).unwrap();
            if let Some(session) = reply.get("result").unwrap_or(reply)["session"].as_str() {
                // If the same editor was reopened while the first request was
                // running, its own start response will claim this session.
                if !state
                    .page
                    .as_ref()
                    .is_some_and(|page| page.read(cx).target == target)
                {
                    request(
                        &self.tx,
                        "stop",
                        json!({"session":session, "link":target.link}),
                    );
                    state.park(target, session.to_owned());
                }
            }
        }
        true
    }

    pub(crate) fn editor_stream_visibility(&self, visible: bool, cx: &mut Context<Self>) {
        if let Some(page) = &self.screens.editor_stream.page {
            if page.read(cx).visible != visible {
                page.update(cx, |page, _| {
                    page.visible = visible;
                    page.wake();
                    if visible {
                        page.last_request = None;
                    } else {
                        page.video.stop();
                        page.release_input();
                    }
                });
            }
        }
    }

    pub(crate) fn editor_stream_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.screens.editor_stream.wanted = None;
        self.editor_stream_drop(window, cx);
        self.screens.parts.notify(Self::viewer_part, cx);
        cx.notify();
    }

    fn editor_stream_drop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = self.screens.editor_stream.page.take() {
            let target = page.read(cx).target.clone();
            let start = page
                .read(cx)
                .pending
                .as_ref()
                .filter(|pending| pending.start)
                .map(|pending| pending.id);
            let state = &mut self.screens.editor_stream;
            if let Some(start) = start {
                if state.canceled_starts.len() == 24 {
                    state.canceled_starts.pop_front();
                }
                state.canceled_starts.push_back((start, target.clone()));
            }
            if let Some(session) = page.update(cx, |pane, _| pane.stop(window)) {
                state.park(target, session);
            }
        }
    }

    pub(crate) fn editor_stream_select(
        &mut self,
        app: StreamApp,
        mode: stream_controls::EditorMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match mode {
            stream_controls::EditorMode::Stream => {
                if let Some(id) = self.data["thread"]["id"].as_str() {
                    self.screens.editor_stream.wanted = Some((id.to_owned(), app));
                }
                if app == StreamApp::KiCad {
                    self.kicad_view(cx);
                } else {
                    crate::screens::viewer::set_mech_native(self, false);
                }
            }
            stream_controls::EditorMode::Native => {
                self.editor_stream_close(window, cx);
                if app == StreamApp::KiCad {
                    self.kicad_edit(cx);
                } else {
                    crate::screens::viewer::set_mech_native(self, false);
                    self.solidcraft_sync(cx);
                }
            }
        }
        self.screens.parts.notify(Self::viewer_part, cx);
        cx.notify();
    }

    pub(crate) fn editor_edit(
        &mut self,
        app: StreamApp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &self.screens.editor_stream;
        let open = self.data["thread"]["viewer"]["open"]
            .as_str()
            .unwrap_or_default();
        let offer = Offer::find(self, open)
            .filter(|offer| offer.target.app == app && offer.target.link == state.link);
        let use_stream = state.available
            && offer.is_some_and(|o| {
                !o.native
                    || stream_controls::mode(app, cx) == Some(stream_controls::EditorMode::Stream)
            });
        self.editor_stream_select(
            app,
            if use_stream {
                stream_controls::EditorMode::Stream
            } else {
                stream_controls::EditorMode::Native
            },
            window,
            cx,
        );
    }

    pub(crate) fn editor_stream_selected(&self, app: StreamApp) -> bool {
        let id = self.data["thread"]["id"].as_str();
        self.screens
            .editor_stream
            .wanted
            .as_ref()
            .is_some_and(|(wanted, kind)| id == Some(wanted.as_str()) && app == *kind)
    }

    pub(crate) fn editor_stream_view(
        &mut self,
        open: &str,
        light: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Option<Entity<EditorStream>>, Option<AnyElement>) {
        use stream_controls::EditorMode;
        let offer = Offer::find(self, open);
        let address = self
            .screens
            .attacher
            .target
            .as_ref()
            .map(|t| t.addr.clone());
        if self.screens.editor_stream.address != address {
            self.editor_stream_drop(window, cx);
            self.screens.editor_stream = State {
                address,
                ..Default::default()
            };
            self.editor_stream_probe(cx);
        }
        if let Some(offer) = &offer {
            if self.screens.editor_stream.link != offer.target.link {
                self.screens.editor_stream.link = offer.target.link.clone();
                self.screens.editor_stream.available = false;
                self.editor_stream_probe(cx);
            }
        }
        let Some(offer) = offer.filter(|_| self.screens.editor_stream.available) else {
            self.editor_stream_drop(window, cx);
            return (None, None);
        };
        let app = offer.target.app;
        let chosen = stream_controls::mode(app, cx).unwrap_or(if offer.native {
            EditorMode::Native
        } else {
            EditorMode::Stream
        });
        let wanted = self
            .screens
            .editor_stream
            .wanted
            .as_ref()
            .is_some_and(|(id, kind)| id == &offer.thread && *kind == app);
        if wanted {
            if !self
                .screens
                .editor_stream
                .page
                .as_ref()
                .is_some_and(|p| p.read(cx).target == offer.target)
            {
                self.editor_stream_drop(window, cx);
                let tx = self.tx.clone();
                let parked = &mut self.screens.editor_stream.parked;
                let session = parked
                    .iter()
                    .position(|(target, _)| target == &offer.target)
                    .and_then(|index| parked.remove(index))
                    .map(|(_, session)| session);
                self.screens.editor_stream.page =
                    Some(cx.new(|cx| EditorStream::new(offer.target, session, tx, light, cx)));
            }
        } else {
            self.editor_stream_drop(window, cx);
        }
        self.editor_stream_visibility(window.is_window_active(), cx);
        let page = self.screens.editor_stream.page.clone();
        let owner = cx.entity().downgrade();
        let handle = window.window_handle();
        let label = match app {
            StreamApp::KiCad => "KiCad",
            StreamApp::SolidCraft => "SolidCraft",
            _ => return (None, None),
        };
        let menu = if offer.native {
            stream_controls::editor_menu(
                app,
                chosen,
                if page.is_some() { label } else { "" },
                light,
                window,
                cx,
                move |mode, cx| {
                    let owner = owner.clone();
                    let _ = handle.update(cx, |_, window, cx| {
                        let _ = owner.update(cx, |app_state, cx| {
                            app_state.editor_stream_select(app, mode, window, cx)
                        });
                    });
                },
            )
        } else if page.is_some() {
            stream_controls::quality_menu(app, light, window, cx)
        } else {
            div()
                .id("editor-stream-open")
                .cursor_pointer()
                .px_2()
                .child(trs(label))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.editor_stream_select(app, EditorMode::Stream, window, cx)
                }))
                .into_any_element()
        };
        (page, Some(menu))
    }

    pub(crate) fn editor_stream_probe(&mut self, cx: &mut Context<Self>) {
        if self.screens.editor_stream.address.is_some() {
            let link = &self.screens.editor_stream.link;
            self.screens.editor_stream.caps = request(&self.tx, "caps", json!({"link":link}));
            if let Some(page) = &self.screens.editor_stream.page {
                if page.read(cx).target.link == *link {
                    page.update(cx, |page, _| page.start());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::pointer_in_image;

    #[test]
    fn pointer_excludes_bars_and_can_release_a_drag_outside_the_frame() {
        let pane = (600., 600.);
        let frame = (600., 300.);
        assert_eq!(
            pointer_in_image((300., 300.), pane, frame, false),
            Some((0.5, 0.5))
        );
        assert_eq!(pointer_in_image((300., 120.), pane, frame, false), None);
        assert_eq!(
            pointer_in_image((300., 120.), pane, frame, true),
            Some((0.5, 0.0))
        );
    }
}
