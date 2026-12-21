//! Desktop capture is bound to a window of the exact process the hub launched.
use super::{random, valid_key, HEIGHT, WIDTH};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::Value;
use std::{
    collections::{hash_map::DefaultHasher, HashMap, HashSet},
    fs,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use tokio::process::Command;

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(target_os = "windows", path = "windows.rs")]
mod desktop_os;
pub(super) use desktop_os::{available, kicad_program, unavailable};

pub(super) struct Display {
    scratch: PathBuf,
    shown: Option<desktop_os::Window>,
    pointer: (f64, f64),
    buttons: HashSet<u64>,
    keys: HashSet<String>,
    key_targets: HashMap<String, desktop_os::Window>,
    capture_busy: Arc<AtomicBool>,
}

impl Drop for Display {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.scratch);
    }
}

pub(super) enum Input<'a> {
    Move,
    Button { button: u64, down: bool },
    Scroll { delta: i32 },
    Key { key: &'a str, down: bool },
}

impl Display {
    pub(super) async fn start(home: &Path) -> Result<Self, String> {
        let nonce = URL_SAFE_NO_PAD.encode(random::<18>()?);
        let scratch = home.join(format!("editor-stream-{nonce}"));
        use crate::plat::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&scratch)
            .map_err(|e| format!("Could not create editor settings: {e}"))?;
        Ok(Self {
            scratch,
            shown: None,
            pointer: (0.5, 0.5),
            buttons: Default::default(),
            keys: Default::default(),
            key_targets: Default::default(),
            capture_busy: Default::default(),
        })
    }

    pub(super) fn scratch(&self) -> &Path {
        &self.scratch
    }
    pub(super) fn dimensions(&self) -> (u32, u32) {
        self.shown.map_or((WIDTH, HEIGHT), |window| window.size())
    }
    pub(super) fn env(&self, _command: &mut Command) {}
    pub(super) fn is_running(&mut self) -> bool {
        true
    }

    pub(super) async fn capture(
        &mut self,
        pid: u32,
        skip: impl FnOnce(u64, u32, u32) -> bool + Send + 'static,
    ) -> Result<Option<(u64, image::RgbImage)>, String> {
        if self.capture_busy.swap(true, Ordering::AcqRel) {
            return Err("The editor capture has not responded".into());
        }
        struct Busy(Arc<AtomicBool>);
        impl Drop for Busy {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let busy = Busy(self.capture_busy.clone());
        let capture = tokio::task::spawn_blocking(move || {
            let _busy = busy;
            let Some(window) = desktop_os::find(pid)? else {
                return Ok(None);
            };
            let image = window.capture(pid)?;
            let (width, height) = image.dimensions();
            let mut hash = DefaultHasher::new();
            (window.identity(), width, height).hash(&mut hash);
            hash.write(image.as_raw());
            let content = hash.finish();
            let frame = (!skip(content, width, height)).then_some((content, image));
            Ok::<_, String>(Some((window, frame)))
        });
        let captured = tokio::time::timeout(Duration::from_millis(2500), capture)
            .await
            .map_err(|_| "The editor capture did not respond")?
            .map_err(|e| e.to_string())??;
        let shown = captured.as_ref().map(|(window, _)| *window);
        if self.shown.map(|window| window.identity()) != shown.map(|window| window.identity()) {
            self.release_input(pid).await;
        }
        self.shown = shown;
        Ok(captured.and_then(|(_, frame)| frame))
    }

    pub(super) async fn release_input(&mut self, pid: u32) {
        if let Some(window) = self.shown {
            for (key, target) in self.key_targets.drain() {
                self.keys.remove(&key);
                let _ = target.input(
                    pid,
                    self.pointer,
                    &self.buttons,
                    &self.keys,
                    Input::Key {
                        key: &key,
                        down: false,
                    },
                );
            }
            let buttons = std::mem::take(&mut self.buttons);
            for button in buttons {
                let _ = window.input(
                    pid,
                    self.pointer,
                    &self.buttons,
                    &self.keys,
                    Input::Button {
                        button,
                        down: false,
                    },
                );
            }
        }
        self.key_targets.clear();
        self.buttons.clear();
        self.keys.clear();
    }

    pub(super) async fn input(&mut self, pid: u32, p: &Value) -> Result<(), String> {
        let window = self.shown.ok_or("Editor window has not opened yet")?;
        let kind = p["kind"].as_str().unwrap_or_default();
        match (p["x"].as_f64(), p["y"].as_f64()) {
            (Some(x), Some(y)) if (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) => {
                self.pointer = (x, y)
            }
            (None, None) if kind != "move" => {}
            _ => return Err("Invalid editor pointer coordinates".into()),
        }
        let (target, input) = match kind {
            "move" => (window, Input::Move),
            "down" | "up" => {
                let button = p["button"]
                    .as_u64()
                    .filter(|b| (1..=3).contains(b))
                    .ok_or("Invalid editor mouse button")?;
                let down = kind == "down";
                if down {
                    self.buttons.insert(button);
                } else {
                    self.buttons.remove(&button);
                }
                (window, Input::Button { button, down })
            }
            "scroll" => {
                let delta = p["delta"].as_f64().unwrap_or(0.0).clamp(-6.0, 6.0);
                if delta == 0.0 {
                    return Ok(());
                }
                (
                    window,
                    Input::Scroll {
                        delta: (delta.signum() * delta.abs().ceil()) as i32,
                    },
                )
            }
            "keyDown" | "keyUp" => {
                let key = p["key"]
                    .as_str()
                    .filter(|k| valid_key(k))
                    .ok_or("Invalid editor key")?;
                let down = kind == "keyDown";
                let target = if down {
                    self.keys.insert(key.into());
                    *self.key_targets.entry(key.into()).or_insert(window)
                } else {
                    self.keys.remove(key);
                    self.key_targets.remove(key).unwrap_or(window)
                };
                (target, Input::Key { key, down })
            }
            _ => return Err("Unknown editor input".into()),
        };
        target.input(pid, self.pointer, &self.buttons, &self.keys, input)
    }
}
