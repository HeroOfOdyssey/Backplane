//! Per-device 2D board and schematic colors. Keep the renderer's hot path independent of storage and editor state.
use super::ae_theme;
use crate::{i18n::t, input::TextInput, theme, Backplane};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::{cell::RefCell, sync::LazyLock};

type Colors = [u32; 25];
static PRESETS: LazyLock<serde_json::Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../assets/kicad/colors/board-profiles.json"
    ))
    .unwrap()
});
fn preset(key: &str, schematic: bool) -> Colors {
    let source = if schematic {
        &PRESETS["schematic"]
    } else {
        &*PRESETS
    };
    source[key]
        .as_str()
        .unwrap()
        .split_whitespace()
        .map(|s| u32::from_str_radix(s, 16).unwrap())
        .collect::<Vec<_>>()
        .try_into()
        .unwrap()
}
const BUILTINS: [&str; 8] = [
    "midnight",
    "porcelain",
    "classic",
    "synthwave",
    "toxic",
    "flare",
    "riso",
    "blueprint",
];
const COUNT: usize = BUILTINS.len();

#[derive(Clone, Default, Serialize, Deserialize)]
struct Library {
    #[serde(skip)]
    schematic: bool,
    #[serde(default)]
    preserve_ink: bool,
    selected: usize,
    custom: Vec<(String, Colors)>,
    #[serde(default, rename = "presetCount")]
    preset_count: Option<usize>,
}
impl Library {
    // Older libraries put the first user profile immediately after Classic.
    fn restore(mut self) -> Option<Self> {
        let count = self.preset_count.unwrap_or(3);
        if !(3..=COUNT).contains(&count) || self.selected >= count + self.custom.len() {
            return None;
        }
        if self.selected >= count {
            self.selected += COUNT - count;
        }
        self.preset_count = Some(COUNT);
        Some(self)
    }
    fn read(schematic: bool) -> Self {
        if cfg!(test) {
            return Self {
                schematic,
                ..Self::default()
            };
        }
        let mut lib = crate::launch::saved_path()
            .and_then(|p| {
                std::fs::read(p.with_file_name(if schematic {
                    "schematic-colors.json"
                } else {
                    "board-colors.json"
                }))
                .ok()
            })
            .and_then(|bytes| serde_json::from_slice::<Self>(&bytes).ok())
            .and_then(Self::restore)
            .filter(|s| {
                s.custom.iter().all(|(name, colors)| {
                    !name.trim().is_empty() && colors.iter().all(|c| *c <= 0xffffff)
                })
            })
            .unwrap_or_default();
        lib.schematic = schematic;
        lib
    }
    fn colors(&self, index: usize, light: bool) -> Colors {
        match index {
            2 if self.schematic => {
                let p = ae_theme::palette(light);
                std::array::from_fn(|i| p.sch.get(i).map_or(p.sch_bg, |x| x.0))
            }
            2 => ae_theme::palette(light).board.map(|(rgb, _)| rgb),
            i if i < COUNT => preset(BUILTINS[i], self.schematic),
            _ => self.custom[index - COUNT].1,
        }
    }
    fn name(&self, index: usize) -> String {
        match index {
            0 => t("board.colors.midnight"),
            1 => t("board.colors.porcelain"),
            2 => t("board.colors.classic"),
            3 => t("board.colors.synthwave"),
            4 => t("board.colors.toxic"),
            5 => t("board.colors.flare"),
            6 => t("board.colors.riso"),
            7 => t("board.colors.blueprint"),
            _ => self.custom[index - COUNT].0.clone(),
        }
    }
    fn install(mut self) -> std::io::Result<()> {
        let schematic = self.schematic;
        self.preset_count = Some(COUNT);
        let path = crate::launch::saved_path()
            .ok_or(std::io::ErrorKind::NotFound)?
            .with_file_name(if schematic {
                "schematic-colors.json"
            } else {
                "board-colors.json"
            });
        std::fs::create_dir_all(path.parent().unwrap())?;
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec(&self)?)?;
        std::fs::rename(tmp, path)?;
        state(schematic).with_borrow_mut(|s| *s = State::new(self, s.generation.wrapping_add(1)));
        Ok(())
    }
}

struct State {
    library: Library,
    active: Option<Colors>,
    generation: u32,
}
impl State {
    fn new(library: Library, generation: u32) -> Self {
        let active = (library.selected != 2).then(|| library.colors(library.selected, false));
        Self {
            library,
            active,
            generation,
        }
    }
}
thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::new(Library::read(false), 0));
    static SHEET: RefCell<State> = RefCell::new(State::new(Library::read(true), 0));
}
fn state(schematic: bool) -> &'static std::thread::LocalKey<RefCell<State>> {
    if schematic {
        &SHEET
    } else {
        &STATE
    }
}
pub fn color(schematic: bool, layer: u32, fallback: u32) -> u32 {
    state(schematic).with_borrow(|s| {
        s.active
            .as_ref()
            .and_then(|c| c.get(layer as usize))
            .copied()
            .unwrap_or(fallback)
    })
}
pub fn schematic_ink(rgb: u32, bg: u32) -> u32 {
    if SHEET.with_borrow(|s| s.library.preserve_ink) {
        return rgb;
    }
    let brightness =
        |c: u32| ((c >> 16) * 299 + ((c >> 8) & 255) * 587 + (c & 255) * 114) as f64 / 1000.;
    let (ink, paper) = (brightness(rgb), brightness(bg));
    if (ink - paper).abs() >= 110. {
        return rgb;
    }
    let (end, target) = if paper < 128. {
        (255., paper + 110.)
    } else {
        (0., paper - 110.)
    };
    let blend = (target - ink) / (end - ink);
    let channel = |shift: u32| {
        let v = ((rgb >> shift) & 255) as f64;
        (v + (end - v) * blend).round() as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}
pub fn generation(schematic: bool) -> u32 {
    state(schematic).with_borrow(|s| s.generation)
}

#[derive(Default)]
pub struct Editor {
    expanded: bool,
    deleting: bool,
    error: Option<String>,
    draft: Option<Draft>,
}
struct Draft {
    generation: u32,
    name: Entity<TextInput>,
    fields: Vec<Entity<TextInput>>,
    more: bool,
    picker: Option<usize>,
}

fn parse(s: &str) -> Option<u32> {
    let hex = s.trim().strip_prefix('#').unwrap_or(s.trim());
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}
fn field(cx: &mut Context<Backplane>, text: String, hint: String) -> Entity<TextInput> {
    let input = cx.new(|cx| {
        let mut input = TextInput::new(cx).field().hint(hint.into());
        input.set(text, cx);
        input
    });
    cx.observe(&input, |_, _, cx| cx.notify()).detach();
    input
}
fn preview(colors: Colors, schematic: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap_1()
        .px_2()
        .py_1()
        .bg(rgb(colors[24]))
        .children(
            (if schematic { [14, 6, 17] } else { [12, 5, 16] })
                .map(|i| div().size(px(9.)).bg(rgb(colors[i]))),
        )
}
impl Editor {
    fn commit(&mut self, lib: Library) {
        let schematic = lib.schematic;
        if lib.install().is_ok() {
            *self = Editor {
                expanded: true,
                ..Default::default()
            };
        } else {
            self.error = Some(if schematic {
                t("schematic.colors.failed")
            } else {
                t("board.colors.failed")
            });
        }
    }
    fn save(&mut self, cx: &App, schematic: bool) {
        let Some(draft) = &self.draft else { return };
        if draft.generation != generation(schematic) {
            return;
        }
        let mut lib = state(schematic).with_borrow(|s| s.library.clone());
        let name = draft.name.read(cx).content.trim().to_owned();
        if name.is_empty()
            || name.chars().count() > 40
            || (0..COUNT + lib.custom.len()).any(|i| {
                let existing = lib.name(i);
                existing.to_lowercase() == name.to_lowercase()
                    && (i < COUNT || i != lib.selected || name != existing)
            })
        {
            self.error = Some(t("board.colors.name.error"));
            return;
        }
        let mut colors = [0; 25];
        for (i, input) in draft.fields.iter().enumerate() {
            let Some(c) = parse(&input.read(cx).content) else {
                self.error = Some(format!(
                    "{} · {}",
                    label(i, schematic),
                    t("board.colors.invalid")
                ));
                return;
            };
            colors[i] = c;
        }
        if lib.selected >= COUNT && name == lib.name(lib.selected) {
            lib.custom[lib.selected - COUNT].1 = colors;
        } else {
            lib.selected = COUNT + lib.custom.len();
            lib.custom.push((name, colors));
        }
        self.commit(lib);
    }
}
fn label(i: usize, schematic: bool) -> String {
    if schematic && i < 24 {
        return t("schematic.colors.layers")
            .split('|')
            .nth(i)
            .unwrap_or_default()
            .into();
    }
    match i {
        24 => t("board.colors.canvas"),
        23 => t("board.colors.via"),
        _ => PRESETS["layers"]
            .as_str()
            .unwrap()
            .split_whitespace()
            .nth(i)
            .unwrap()
            .into(),
    }
}
pub fn panel(
    cx: &mut Context<Backplane>,
    slot: usize,
    light: bool,
    ui: &Editor,
    schematic: bool,
) -> Div {
    let first = if schematic {
        [24, 14, 17, 6, 2, 7, 5, 12]
    } else {
        [24, 12, 5, 13, 16, 3, 22, 23]
    };
    let lib = state(schematic).with_borrow(|s| s.library.clone());
    let current = lib.selected;
    let c = |n: &str| theme::color(light, n);
    let button = |id: String| {
        div()
            .id(SharedString::from(id))
            .flex()
            .items_center()
            .gap_2()
            .px_1()
            .py_1()
            .cursor_pointer()
            .hover(|d| d.bg(c("raise")))
    };
    let mut body = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(220.))
        .gap_1()
        .text_size(crate::scale::tpx(12.))
        .border_b_1()
        .border_color(c("line"))
        .pb_1()
        .child(
            button("board-style".into())
                .justify_between()
                .child(if schematic {
                    t("schematic.colors.title")
                } else {
                    t("board.colors.title")
                })
                .child(preview(
                    {
                        let mut colors = lib.colors(current, light);
                        if let Some(d) = ui
                            .draft
                            .as_ref()
                            .filter(|d| d.generation == generation(schematic))
                        {
                            for i in first {
                                colors[i] =
                                    parse(&d.fields[i].read(cx).content).unwrap_or(colors[i]);
                            }
                        }
                        colors
                    },
                    schematic,
                ))
                .child(if ui.expanded { "−" } else { "+" })
                .on_click(cx.listener(move |app, _, _, cx| {
                    let ui = &mut app.screens.plots[slot].style_ui[schematic as usize];
                    ui.expanded = !ui.expanded;
                    cx.notify();
                })),
        );
    if !ui.expanded {
        return body;
    }
    if let Some(d) = ui
        .draft
        .as_ref()
        .filter(|d| d.generation == generation(schematic))
    {
        let box_for = |input: &Entity<TextInput>| {
            div()
                .h(px(26.))
                .bg(c("raise"))
                .px_1()
                .border_1()
                .border_color(c("line"))
                .child(input.clone())
        };
        body = body.child(box_for(&d.name));
        for i in first
            .into_iter()
            .chain((0..24).filter(|i| d.more && !first.contains(i)))
        {
            let color = parse(&d.fields[i].read(cx).content).unwrap_or(0);
            body = body.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id(SharedString::from(format!("board-swatch-{i}")))
                            .size(px(22.))
                            .cursor_pointer()
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(d) =
                                    &mut app.screens.plots[slot].style_ui[schematic as usize].draft
                                {
                                    d.picker = (d.picker != Some(i)).then_some(i);
                                }
                                cx.notify();
                            }))
                            .border_1()
                            .border_color(c("line"))
                            .bg(rgb(color)),
                    )
                    .child(div().flex_1().child(label(i, schematic)))
                    .child(box_for(&d.fields[i]).w(px(96.))),
            );
            if d.picker == Some(i) {
                for (j, row) in [
                    [
                        0x091523, 0x1e1e1e, 0x475963, 0xf7f4eb, 0xffffff, 0xffda85, 0xff8952,
                        0xc54323,
                    ],
                    [
                        0x168cb8, 0x086aaf, 0x44e1b9, 0x198372, 0x79da9d, 0xb993ff, 0x7949c3,
                        0xfd7298,
                    ],
                ]
                .into_iter()
                .enumerate()
                {
                    body = body.child(div().flex().gap_1().children(
                        row.into_iter().enumerate().map(|(k, hex)| {
                            let input = d.fields[i].clone();
                            div()
                                .id(SharedString::from(format!("board-chip-{i}-{j}-{k}")))
                                .size(px(23.))
                                .bg(rgb(hex))
                                .border_1()
                                .border_color(c("line"))
                                .cursor_pointer()
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    input.update(cx, |input, cx| {
                                        input.set(format!("{hex:06X}"), cx)
                                    });
                                    cx.notify();
                                }))
                        }),
                    ));
                }
            }
        }
        body = body.child(
            button("board-more".into())
                .child(t("board.colors.other"))
                .child(if d.more { "−" } else { "+" })
                .on_click(cx.listener(move |app, _, _, cx| {
                    if let Some(d) = &mut app.screens.plots[slot].style_ui[schematic as usize].draft
                    {
                        d.more = !d.more;
                    }
                    cx.notify();
                })),
        );
        let update = current >= COUNT && d.name.read(cx).content.trim() == lib.name(current);
        body = body.child(
            div()
                .flex()
                .gap_2()
                .child(
                    button("board-save".into())
                        .text_color(c("accent"))
                        .child(if update {
                            t("board.colors.update")
                        } else {
                            t("common.save")
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.screens.plots[slot].style_ui[schematic as usize]
                                .save(cx, schematic);
                            cx.notify();
                        })),
                )
                .child(
                    button("board-cancel".into())
                        .child(t("common.cancel"))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.screens.plots[slot].style_ui[schematic as usize] = Editor {
                                expanded: true,
                                ..Default::default()
                            };
                            cx.notify();
                        })),
                ),
        );
    } else {
        if schematic {
            body = body.child(
                button("schematic-contrast".into())
                    .child(if lib.preserve_ink { "○" } else { "✓" })
                    .child(div().flex_1().child(t("schematic.colors.contrast")))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let mut next = SHEET.with_borrow(|s| s.library.clone());
                        next.preserve_ink = !next.preserve_ink;
                        app.screens.plots[slot].style_ui[1].commit(next);
                        cx.notify();
                    })),
            );
        }
        for i in 0..COUNT + lib.custom.len() {
            body = body.child(
                button(format!("board-profile-{i}"))
                    .child(preview(lib.colors(i, light), schematic))
                    .child(div().flex_1().truncate().child(lib.name(i)))
                    .when(i == current, |d| d.text_color(c("accent")).child("✓"))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let mut lib = state(schematic).with_borrow(|s| s.library.clone());
                        if i < COUNT + lib.custom.len() {
                            lib.selected = i;
                            app.screens.plots[slot].style_ui[schematic as usize].commit(lib);
                        }
                        cx.notify();
                    })),
            );
        }
        body = body.child(
            button("board-edit".into())
                .text_color(c("accent"))
                .child(t("board.colors.edit"))
                .on_click(cx.listener(move |app, _, _, cx| {
                    let lib = state(schematic).with_borrow(|s| s.library.clone());
                    let name = if lib.selected >= COUNT {
                        lib.name(lib.selected)
                    } else {
                        String::new()
                    };
                    app.screens.plots[slot].style_ui[schematic as usize] = Editor {
                        expanded: true,
                        draft: Some(Draft {
                            generation: generation(schematic),
                            name: field(cx, name, t("board.colors.name")),
                            fields: lib
                                .colors(lib.selected, light)
                                .iter()
                                .map(|n| field(cx, format!("{n:06X}"), String::new()))
                                .collect(),
                            more: false,
                            picker: None,
                        }),
                        ..Default::default()
                    };
                    cx.notify();
                })),
        );
        if current >= COUNT {
            let confirm = ui.deleting;
            let rev = generation(schematic);
            body = body.child(
                button("board-delete".into())
                    .text_color(c("warn"))
                    .child(if confirm {
                        t("board.colors.remove")
                    } else {
                        t("common.delete")
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        let ui = &mut app.screens.plots[slot].style_ui[schematic as usize];
                        if confirm && rev == generation(schematic) {
                            let mut lib = state(schematic).with_borrow(|s| s.library.clone());
                            lib.custom.remove(current - COUNT);
                            lib.selected = 0;
                            ui.commit(lib);
                        } else {
                            ui.deleting = true
                        }
                        cx.notify();
                    })),
            );
        }
    }
    if let Some(err) = &ui.error {
        body = body.child(div().text_color(c("warn")).child(err.clone()));
    }
    body
}
#[cfg(test)]
mod tests {
    use super::{parse, Library, State, COUNT};
    #[test]
    fn schematic_palette_and_authored_ink_are_independent() {
        let lib = Library {
            schematic: true,
            ..Library::default()
        };
        assert_eq!(lib.colors(0, true)[14], 0x4ae8c4);
        assert_eq!(
            lib.colors(2, false)[24],
            super::ae_theme::palette(false).sch_bg
        );
        assert_ne!(lib.colors(2, true)[14], lib.colors(2, false)[14]);
        assert_eq!(super::schematic_ink(0xffffff, 0x091523), 0xffffff);
        assert_ne!(super::schematic_ink(0x143956, 0x091523), 0x143956);
    }
    #[test]
    fn profile_roundtrip_and_classic() {
        let mut library = Library::default();
        assert_eq!(library.colors(0, false)[24], 0x091523);
        assert_eq!(library.colors(1, true)[5], 0x086aaf);
        assert_ne!(library.colors(2, false)[12], library.colors(2, true)[12]);
        library.custom.push(("Test".into(), [0x123456; 25]));
        library.selected = 3;
        library = library.restore().unwrap();
        assert_eq!(library.selected, COUNT);
        for i in 3..COUNT {
            let colors = library.colors(i, false);
            assert_ne!(colors[5], colors[12]);
            assert_ne!(colors[24], colors[16]);
            assert_eq!(colors, library.colors(i, true));
        }
        let copy: Library = serde_json::from_slice(&serde_json::to_vec(&library).unwrap()).unwrap();
        assert_eq!(State::new(copy, 0).active.unwrap()[24], 0x123456);
        assert_eq!(parse(" #fffFFF "), Some(0xffffff));
        assert_eq!(parse("+12345"), None);
    }
}
