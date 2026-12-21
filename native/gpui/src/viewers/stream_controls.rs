//! Shared stream preferences and the compact quality menu used by remote viewers.
use super::stream_policy::{StreamLimits, StreamPreferences, StreamPreset};
use crate::{i18n::t, scale::tpx, theme};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StreamApp {
    Browser,
    KiCad,
    SolidCraft,
}

impl StreamApp {
    fn menu_id(self) -> &'static str {
        match self {
            Self::Browser => "browser-stream-quality",
            Self::KiCad => "kicad-stream-quality",
            Self::SolidCraft => "solidcraft-stream-quality",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditorMode {
    Native,
    Stream,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    shared: StreamPreferences,
    overrides: BTreeMap<StreamApp, StreamPreferences>,
    modes: BTreeMap<StreamApp, EditorMode>,
}

impl Global for Saved {}

impl Saved {
    fn effective(&self, app: StreamApp) -> StreamPreferences {
        self.overrides.get(&app).copied().unwrap_or(self.shared)
    }

    fn edit(&mut self, app: StreamApp) -> &mut StreamPreferences {
        self.overrides.get_mut(&app).unwrap_or(&mut self.shared)
    }
}

fn settings_path() -> Option<std::path::PathBuf> {
    Some(crate::local::path()?.with_extension("streaming.json"))
}

fn settings(cx: &mut App) -> &Saved {
    if cx.try_global::<Saved>().is_none() {
        let saved = settings_path()
            .and_then(|path| std::fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        cx.set_global::<Saved>(saved);
    }
    cx.global::<Saved>()
}

fn save(cx: &mut App, change: impl FnOnce(&mut Saved)) {
    settings(cx);
    let saved = cx.global_mut::<Saved>();
    change(saved);
    if let (Some(path), Ok(bytes)) = (settings_path(), serde_json::to_vec_pretty(saved)) {
        let write = || -> std::io::Result<()> {
            if let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent)?;
            }
            let temp = path.with_extension(format!("streaming.{}.tmp", std::process::id()));
            std::fs::write(&temp, bytes)?;
            std::fs::rename(&temp, path)
        };
        if let Err(error) = write() {
            eprintln!("stream preferences: {error}");
        }
    }
    cx.refresh_windows();
}

pub fn preferences(app: StreamApp, cx: &mut App) -> StreamPreferences {
    settings(cx).effective(app)
}

pub fn mode(app: StreamApp, cx: &mut App) -> Option<EditorMode> {
    settings(cx).modes.get(&app).copied()
}

pub fn set_mode(app: StreamApp, mode: EditorMode, cx: &mut App) {
    save(cx, |saved| {
        saved.modes.insert(app, mode);
    });
}

const PRESETS: [StreamPreset; 6] = [
    StreamPreset::Automatic,
    StreamPreset::DataSaver,
    StreamPreset::Balanced,
    StreamPreset::Responsive,
    StreamPreset::HighQuality,
    StreamPreset::Custom,
];

fn preset_label(preset: StreamPreset) -> String {
    match preset {
        StreamPreset::Automatic => t("native.stream.automatic"),
        StreamPreset::DataSaver => t("native.stream.datasaver"),
        StreamPreset::Balanced => t("native.stream.balanced"),
        StreamPreset::Responsive => t("native.stream.responsive"),
        StreamPreset::HighQuality => t("native.stream.highquality"),
        StreamPreset::Custom => t("native.stream.custom"),
    }
}

fn action(
    id: impl Into<ElementId>,
    caption: impl Into<SharedString>,
    light: bool,
    enabled: bool,
    activate: impl Fn(&mut App) + Clone + 'static,
) -> Stateful<Div> {
    let c = |name| theme::color(light, name);
    div()
        .id(id)
        .px_2()
        .py_1()
        .text_color(c(if enabled { "text" } else { "faint" }))
        .child(caption.into())
        .when(enabled, |el| {
            let click = activate.clone();
            el.focusable()
                .tab_stop(true)
                .cursor_pointer()
                .focus(|style| style.bg(c("raise")))
                .hover(|style| style.bg(c("raise")))
                .on_click(move |_, _, cx| click(cx))
                .on_key_down(move |event, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        window.prevent_default();
                        cx.stop_propagation();
                        activate(cx);
                    }
                })
        })
}

fn chosen(chosen: bool, caption: &str) -> String {
    format!("{}  {caption}", if chosen { "✓" } else { " " })
}

pub fn quality_menu(app: StreamApp, light: bool, window: &mut Window, cx: &mut App) -> AnyElement {
    menu(
        app,
        t("native.stream.quality"),
        light,
        window,
        cx,
        true,
        None::<fn(Entity<bool>) -> Vec<AnyElement>>,
    )
}

pub fn editor_menu(
    app: StreamApp,
    current: EditorMode,
    caption: &'static str,
    light: bool,
    window: &mut Window,
    cx: &mut App,
    select: impl Fn(EditorMode, &mut App) + Clone + 'static,
) -> AnyElement {
    let rows = |open: Entity<bool>| {
        [
            (EditorMode::Native, t("native.stream.modenative")),
            (EditorMode::Stream, t("native.stream.modestream")),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (mode, caption))| {
            let select = select.clone();
            let open = open.clone();
            action(
                ("stream-editor-mode", index),
                chosen(mode == current, &caption),
                light,
                true,
                move |cx| {
                    open.update(cx, |open, cx| {
                        *open = false;
                        cx.notify();
                    });
                    if mode != current {
                        set_mode(app, mode, cx);
                    }
                    select(mode, cx);
                },
            )
            .into_any_element()
        })
        .collect()
    };
    menu(
        app,
        caption.to_owned(),
        light,
        window,
        cx,
        current == EditorMode::Stream,
        Some(rows),
    )
}

fn menu(
    app: StreamApp,
    caption: String,
    light: bool,
    window: &mut Window,
    cx: &mut App,
    show_quality: bool,
    mode_rows: Option<impl FnOnce(Entity<bool>) -> Vec<AnyElement>>,
) -> AnyElement {
    let id = app.menu_id();
    let state = window.use_keyed_state(id, cx, |_, _| false);
    let open = *state.read(cx);
    let settings = settings(cx);
    let preferences = settings.effective(app);
    let has_override = settings.overrides.contains_key(&app);
    let c = |name| theme::color(light, name);

    let toggle = state.clone();
    let escape = state.clone();
    let label = if caption.is_empty() { "▾".to_owned() } else { format!("{caption} ▾") };
    let button = action(id, label, light, true, move |cx| {
        if !crate::screens::popover::just_shut(id) {
            toggle.update(cx, |open, cx| {
                *open = !*open;
                cx.notify();
            });
        }
    })
    .border_1()
    .border_color(c("line"))
    .on_key_down(move |event, window, cx| {
        if open && event.keystroke.key == "escape" {
            escape.update(cx, |open, cx| {
                *open = false;
                cx.notify();
            });
            window.prevent_default();
            cx.stop_propagation();
        }
    })
    .when(show_quality, |button| {
        button.tooltip(crate::keys::tip(&preset_label(preferences.preset), "", light))
    });

    let mut anchor = div()
        .relative()
        .flex_none()
        .text_size(tpx(12.))
        .child(button);
    if open {
        let outside = state.clone();
        let escape = state.clone();
        let mut menu = div()
            .id("stream-quality-menu")
            .w(tpx(276.))
            .max_h(tpx(520.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .p_1()
            .bg(c("panel"))
            .border_1()
            .border_color(c("line"))
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(move |_, _, cx| {
                outside.update(cx, |open, cx| {
                    *open = false;
                    cx.notify();
                });
                crate::screens::popover::shut(id);
            })
            .on_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" {
                    escape.update(cx, |open, cx| {
                        *open = false;
                        cx.notify();
                    });
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        if let Some(rows) = mode_rows {
            menu = menu.children(rows(state));
            if show_quality {
                menu = menu.child(div().border_b_1().border_color(c("line")).my_1());
            }
        }
        if show_quality {
            menu = menu
                .child(action(
                    "stream-quality-override",
                    chosen(has_override, &t("native.stream.override")),
                    light,
                    true,
                    move |cx| {
                        save(cx, |settings| {
                            if has_override {
                                settings.overrides.remove(&app);
                            } else {
                                settings.overrides.insert(app, settings.shared);
                            }
                        });
                    },
                ))
                .child(div().border_b_1().border_color(c("line")).my_1());

            for (index, preset) in PRESETS.into_iter().enumerate() {
                menu = menu.child(action(
                    ("stream-preset", index),
                    chosen(preferences.preset == preset, &preset_label(preset)),
                    light,
                    true,
                    move |cx| {
                        save(cx, |settings| settings.edit(app).preset = preset);
                    },
                ));
            }
            if preferences.preset == StreamPreset::Custom {
                menu = menu.child(custom_controls(app, preferences.limits(), light));
            }
        }
        anchor = anchor.child(
            div().absolute().top(relative(1.)).right_0().child(
                deferred(
                    anchored()
                        .anchor(Corner::TopRight)
                        .snap_to_window_with_margin(px(8.))
                        .child(menu),
                )
                .with_priority(3),
            ),
        );
    }
    anchor.into_any_element()
}

fn custom_controls(app: StreamApp, limits: StreamLimits, light: bool) -> Div {
    let c = |name| theme::color(light, name);
    let mut controls = div()
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(c("line"))
        .pt_1()
        .mt_1();
    for (index, dial) in DIALS.iter().enumerate() {
        let value = (dial.get)(&limits);
        let range = dial.range;
        let change = move |increase: bool, cx: &mut App| {
            save(cx, |settings| {
                let preferences = settings.edit(app);
                let value = (dial.get)(&preferences.limits());
                let next = if increase {
                    value.saturating_add(range.2)
                } else {
                    value.saturating_sub(range.2)
                };
                (dial.set)(&mut preferences.custom, next.clamp(range.0, range.1));
            });
        };
        controls = controls.child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .px_2()
                .child(div().flex_1().child((dial.name)()))
                .child(action(
                    ("stream-decrease", index),
                    "−",
                    light,
                    value > range.0,
                    move |cx| change(false, cx),
                ))
                .child(div().min_w(tpx(36.)).text_center().child(value.to_string()))
                .child(action(
                    ("stream-increase", index),
                    "+",
                    light,
                    value < range.1,
                    move |cx| change(true, cx),
                )),
        );
    }

    for (index, (caption, on, toggle)) in [
        (
            t("native.stream.adaptivefps"),
            limits.adaptive_fps,
            (|l: &mut StreamLimits| l.adaptive_fps = !l.adaptive_fps) as fn(&mut StreamLimits),
        ),
        (
            t("native.stream.pausehidden"),
            limits.pause_when_hidden,
            |l| l.pause_when_hidden = !l.pause_when_hidden,
        ),
        (
            t("native.stream.sharpenidle"),
            limits.sharp_when_idle,
            |l| l.sharp_when_idle = !l.sharp_when_idle,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        controls = controls.child(action(
            ("stream-toggle", index),
            chosen(on, &caption),
            light,
            true,
            move |cx| {
                save(cx, |settings| toggle(&mut settings.edit(app).custom));
            },
        ));
    }

    controls
}

struct Dial {
    name: fn() -> String,
    range: (u32, u32, u32),
    get: fn(&StreamLimits) -> u32,
    set: fn(&mut StreamLimits, u32),
}

const DIALS: [Dial; 6] = [
    Dial {
        name: || t("native.stream.maxbitrate"),
        range: (128, 100_000, 500),
        get: |l| l.max_kbps,
        set: |l, value| l.max_kbps = value,
    },
    Dial {
        name: || t("native.stream.maxwidth"),
        range: (160, 3840, 160),
        get: |l| l.max_width,
        set: |l, value| l.max_width = value,
    },
    Dial {
        name: || t("native.stream.maxheight"),
        range: (120, 2160, 90),
        get: |l| l.max_height,
        set: |l, value| l.max_height = value,
    },
    Dial {
        name: || t("native.stream.maxfps"),
        range: (1, 60, 5),
        get: |l| l.max_fps,
        set: |l, value| l.max_fps = value,
    },
    Dial {
        name: || t("native.stream.imagequality"),
        range: (15, 95, 5),
        get: |l| u32::from(l.jpeg_quality),
        set: |l, value| l.jpeg_quality = value as u8,
    },
    Dial {
        name: || t("native.stream.idlecheck"),
        range: (100, 10_000, 100),
        get: |l| l.idle_interval_ms,
        set: |l, value| l.idle_interval_ms = value,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    #[test]
    fn device_defaults_and_app_overrides_survive_reload() {
        let mut saved = Saved::default();
        saved.edit(StreamApp::Browser).preset = StreamPreset::Responsive;
        saved.overrides.insert(StreamApp::KiCad, saved.shared);
        saved.edit(StreamApp::KiCad).preset = StreamPreset::HighQuality;
        saved
            .modes
            .insert(StreamApp::SolidCraft, EditorMode::Stream);

        let json = serde_json::to_vec(&saved).unwrap();
        let mut saved: Saved = serde_json::from_slice(&json).unwrap();

        assert_eq!(
            saved.effective(StreamApp::Browser).preset,
            StreamPreset::Responsive
        );
        assert_eq!(
            saved.effective(StreamApp::SolidCraft).preset,
            StreamPreset::Responsive
        );
        assert_eq!(
            saved.effective(StreamApp::KiCad).preset,
            StreamPreset::HighQuality
        );
        assert_eq!(saved.modes[&StreamApp::SolidCraft], EditorMode::Stream);

        saved.overrides.remove(&StreamApp::KiCad);
        assert_eq!(saved.effective(StreamApp::KiCad), saved.shared);
    }
}
