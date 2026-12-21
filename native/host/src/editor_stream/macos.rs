use super::Input;
use std::{
    collections::HashSet,
    ffi::c_void,
    path::{Path, PathBuf},
    ptr::null,
};

type CF = *const c_void;
type Event = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Point {
    x: f64,
    y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Rect {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CF;
    fn CGRectMakeWithDictionaryRepresentation(dict: CF, rect: *mut Rect) -> bool;
    fn CGEventCreateMouseEvent(source: CF, kind: u32, point: Point, button: u32) -> Event;
    fn CGEventCreateKeyboardEvent(source: CF, key: u16, down: bool) -> Event;
    fn CGEventCreateScrollWheelEvent(source: CF, unit: u32, count: u32, ...) -> Event;
    fn CGEventSetLocation(event: Event, point: Point);
    fn CGEventSetFlags(event: Event, flags: u64);
    fn CGEventSetIntegerValueField(event: Event, field: u32, value: i64);
    fn CGEventPostToPid(pid: i32, event: Event);
    static kCGWindowNumber: CF;
    static kCGWindowOwnerPID: CF;
    static kCGWindowLayer: CF;
    static kCGWindowBounds: CF;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(array: CF) -> isize;
    fn CFArrayGetValueAtIndex(array: CF, idx: isize) -> CF;
    fn CFDictionaryGetValue(dict: CF, key: CF) -> CF;
    fn CFNumberGetValue(n: CF, kind: isize, out: *mut c_void) -> bool;
    fn CFRelease(object: CF);
}

extern "C" {
    fn bp_editor_capture_available() -> bool;
    fn bp_editor_capture(
        pid: u32,
        window: u32,
        context: *mut c_void,
        result: unsafe extern "C" fn(*mut c_void, *const u8, usize, u32, u32),
    ) -> bool;
}

pub(in super::super) fn available() -> bool {
    unsafe { bp_editor_capture_available() }
}
pub(in super::super) fn unavailable() -> &'static str {
    "Editor streaming needs a signed-in Mac with Screen Recording and Accessibility access"
}
pub(in super::super) fn kicad_program(cli: &str, program: &str) -> Option<PathBuf> {
    let mut dirs = Path::new(cli).ancestors();
    let app = dirs.find(|path| path.extension().is_some_and(|ext| ext == "app"))?;
    let executable = format!("{program}.app/Contents/MacOS/{program}");
    for dir in [
        app.join("Contents/Applications"),
        app.join("Contents/SharedSupport"),
        app.parent()?.into(),
    ] {
        let file = dir.join(&executable);
        if file.is_file() {
            return Some(file);
        }
    }
    None
}

#[derive(Clone, Copy)]
pub(super) struct Window {
    id: u32,
    bounds: Rect,
}

unsafe fn number(dict: CF, key: CF) -> Option<i64> {
    let value = CFDictionaryGetValue(dict, key);
    if value.is_null() {
        return None;
    }
    let mut result = 0i64;
    CFNumberGetValue(value, 4, (&mut result as *mut i64).cast()).then_some(result)
}

pub(super) fn find(pid: u32) -> Result<Option<Window>, String> {
    find_window(pid, None)
}

fn find_window(pid: u32, wanted: Option<u32>) -> Result<Option<Window>, String> {
    unsafe {
        let list = CGWindowListCopyWindowInfo(1 | 16, 0);
        if list.is_null() {
            return Err("The Mac has no graphical session".into());
        }
        let mut selected = None;
        for idx in 0..CFArrayGetCount(list) {
            let dict = CFArrayGetValueAtIndex(list, idx);
            if number(dict, kCGWindowOwnerPID) != Some(i64::from(pid)) {
                continue;
            }
            let Some(layer) = number(dict, kCGWindowLayer) else {
                continue;
            };
            if !(0..=8).contains(&layer) {
                continue;
            }
            let mut bounds = Rect::default();
            let value = CFDictionaryGetValue(dict, kCGWindowBounds);
            if value.is_null()
                || !CGRectMakeWithDictionaryRepresentation(value, &mut bounds)
                || !(160.0..=8192.0).contains(&bounds.width)
                || !(100.0..=8192.0).contains(&bounds.height)
            {
                continue;
            }
            if let Some(id) = number(dict, kCGWindowNumber).and_then(|id| u32::try_from(id).ok()) {
                if wanted.is_some_and(|wanted| wanted != id) {
                    continue;
                }
                selected = Some(Window { id, bounds });
                break;
            }
        }
        CFRelease(list);
        Ok(selected)
    }
}

impl Window {
    pub(super) fn identity(self) -> u32 {
        self.id
    }
    pub(super) fn size(self) -> (u32, u32) {
        (self.bounds.width as u32, self.bounds.height as u32)
    }

    pub(super) fn capture(self, pid: u32) -> Result<image::RgbImage, String> {
        unsafe extern "C" fn received(
            out: *mut c_void,
            data: *const u8,
            len: usize,
            width: u32,
            height: u32,
        ) {
            if data.is_null()
                || width > 2560
                || height > 1600
                || len != width as usize * height as usize * 4
            {
                return;
            }
            let rgba = std::slice::from_raw_parts(data, len);
            let rgb = rgba
                .chunks_exact(4)
                .flat_map(|c| [c[0], c[1], c[2]])
                .collect();
            *out.cast::<Option<image::RgbImage>>() = image::RgbImage::from_raw(width, height, rgb);
        }
        let mut image: Option<image::RgbImage> = None;
        if unsafe {
            bp_editor_capture(
                pid,
                self.id,
                (&mut image as *mut Option<image::RgbImage>).cast(),
                received,
            )
        } {
            return image.ok_or("Invalid editor pixels".into());
        }
        Err("macOS could not capture this editor window".into())
    }

    pub(super) fn input(
        self,
        pid: u32,
        pointer: (f64, f64),
        buttons: &HashSet<u64>,
        keys: &HashSet<String>,
        action: Input<'_>,
    ) -> Result<(), String> {
        if !available() {
            return Err(unavailable().into());
        }
        let window =
            find_window(pid, Some(self.id))?.ok_or("The editor window is no longer visible")?;
        let point = Point {
            x: window.bounds.x + pointer.0 * (window.bounds.width - 1.0),
            y: window.bounds.y + pointer.1 * (window.bounds.height - 1.0),
        };
        let flags = (u64::from(keys.contains("Shift_L")) << 17)
            | (u64::from(keys.contains("Control_L")) << 18)
            | (u64::from(keys.contains("Alt_L")) << 19)
            | (u64::from(keys.contains("Super_L")) << 20);
        unsafe {
            let event = match action {
                Input::Move => {
                    let (kind, button) = if buttons.contains(&1) {
                        (6, 0)
                    } else if buttons.contains(&2) {
                        (27, 2)
                    } else if buttons.contains(&3) {
                        (7, 1)
                    } else {
                        (5, 0)
                    };
                    CGEventCreateMouseEvent(null(), kind, point, button)
                }
                Input::Button { button, down } => {
                    let (kind, number) = match (button, down) {
                        (1, true) => (1, 0),
                        (1, false) => (2, 0),
                        (2, true) => (25, 2),
                        (2, false) => (26, 2),
                        (3, true) => (3, 1),
                        (3, false) => (4, 1),
                        _ => return Err("Invalid editor mouse button".into()),
                    };
                    CGEventCreateMouseEvent(null(), kind, point, number)
                }
                Input::Scroll { delta } => CGEventCreateScrollWheelEvent(null(), 1, 1, -delta),
                Input::Key { key, down } => CGEventCreateKeyboardEvent(
                    null(),
                    key_code(key).ok_or("Unsupported Mac editor key")?,
                    down,
                ),
            };
            if event.is_null() {
                return Err("Could not create editor input".into());
            }
            CGEventSetFlags(event, flags);
            CGEventSetLocation(event, point);
            if matches!(action, Input::Button { .. }) {
                CGEventSetIntegerValueField(event, 1, 1);
            }
            CGEventPostToPid(pid as i32, event);
            CFRelease(event);
            Ok(())
        }
    }
}

fn key_code(key: &str) -> Option<u16> {
    let upper;
    let key = if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() {
        upper = key.to_ascii_lowercase();
        &upper
    } else {
        key
    };
    Some(match key {
        "a" => 0,
        "s" => 1,
        "d" => 2,
        "f" => 3,
        "h" => 4,
        "g" => 5,
        "z" => 6,
        "x" => 7,
        "c" => 8,
        "v" => 9,
        "b" => 11,
        "q" => 12,
        "w" => 13,
        "e" => 14,
        "r" => 15,
        "y" => 16,
        "t" => 17,
        "1" => 18,
        "2" => 19,
        "3" => 20,
        "4" => 21,
        "6" => 22,
        "5" => 23,
        "equal" => 24,
        "9" => 25,
        "7" => 26,
        "minus" => 27,
        "8" => 28,
        "0" => 29,
        "bracketright" => 30,
        "o" => 31,
        "u" => 32,
        "bracketleft" => 33,
        "i" => 34,
        "p" => 35,
        "Return" => 36,
        "l" => 37,
        "j" => 38,
        "apostrophe" => 39,
        "k" => 40,
        "semicolon" => 41,
        "backslash" => 42,
        "comma" => 43,
        "slash" => 44,
        "n" => 45,
        "m" => 46,
        "period" => 47,
        "Tab" => 48,
        "space" => 49,
        "grave" => 50,
        "BackSpace" => 51,
        "Escape" => 53,
        "Super_L" => 55,
        "Shift_L" => 56,
        "Alt_L" => 58,
        "Control_L" => 59,
        "F5" => 96,
        "F6" => 97,
        "F7" => 98,
        "F3" => 99,
        "F8" => 100,
        "F9" => 101,
        "F11" => 103,
        "F13" => 105,
        "F16" => 106,
        "F14" => 107,
        "F10" => 109,
        "F12" => 111,
        "F15" => 113,
        "Insert" => 114,
        "Home" => 115,
        "Page_Up" => 116,
        "Delete" => 117,
        "F4" => 118,
        "End" => 119,
        "F2" => 120,
        "Page_Down" => 121,
        "F1" => 122,
        "Left" => 123,
        "Right" => 124,
        "Down" => 125,
        "Up" => 126,
        _ => return None,
    })
}
