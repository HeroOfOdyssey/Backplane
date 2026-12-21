use super::Input;
use std::{
    collections::HashSet,
    ffi::c_void,
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::Gdi::*,
    UI::{
        Input::KeyboardAndMouse::{IsWindowEnabled, MapVirtualKeyW},
        WindowsAndMessaging::*,
    },
};

#[link(name = "user32")]
extern "system" {
    fn PrintWindow(hwnd: HWND, target: HDC, options: u32) -> i32;
}

pub(in super::super) fn available() -> bool {
    // On a headless service desktop this returns no interactive foreground window.
    !unsafe { GetForegroundWindow() }.is_null()
}
pub(in super::super) fn unavailable() -> &'static str {
    "Editor streaming requires a signed-in Windows desktop"
}
pub(in super::super) fn kicad_program(_cli: &str, _program: &str) -> Option<PathBuf> {
    None
}

#[derive(Clone, Copy)]
pub(super) struct Window {
    hwnd: usize,
    width: u32,
    height: u32,
}

pub(super) fn find(pid: u32) -> Result<Option<Window>, String> {
    struct Search {
        pid: u32,
        best: Option<Window>,
    }
    unsafe extern "system" fn inspect(window: HWND, data: LPARAM) -> i32 {
        let search = &mut *(data as *mut Search);
        if !owns(window, search.pid) || IsWindowVisible(window) == 0 || IsIconic(window) != 0 {
            return 1;
        }
        let mut rect: RECT = zeroed();
        if GetClientRect(window, &mut rect) == 0 {
            return 1;
        }
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        if !(160..=8192).contains(&width)
            || !(100..=8192).contains(&height)
            || i64::from(width) * i64::from(height) > 16_777_216
        {
            return 1;
        }
        let (width, height) = (width as u32, height as u32);
        // Modal dialogs are topmost and typically disable the main window.
        if IsWindowEnabled(window) == 0 {
            return 1;
        }
        if search
            .best
            .is_none_or(|old| width * height > old.width * old.height)
            || GetWindow(window, GW_OWNER) != null_mut()
        {
            search.best = Some(Window {
                hwnd: window as usize,
                width,
                height,
            });
        }
        if GetWindow(window, GW_OWNER) == null_mut() {
            1
        } else {
            0
        }
    }
    let mut search = Search { pid, best: None };
    unsafe { EnumWindows(Some(inspect), &mut search as *mut Search as LPARAM) };
    Ok(search.best)
}

unsafe fn owns(hwnd: HWND, pid: u32) -> bool {
    let mut owner = 0;
    GetWindowThreadProcessId(hwnd, &mut owner) != 0 && owner == pid
}

struct Dib {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    pixels: *mut c_void,
}
impl Drop for Dib {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_null() {
                SelectObject(self.dc, self.old);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            DeleteDC(self.dc);
        }
    }
}

impl Window {
    pub(super) fn identity(self) -> usize {
        self.hwnd
    }
    pub(super) fn size(self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(super) fn capture(self, pid: u32) -> Result<image::RgbImage, String> {
        let window = self.hwnd as HWND;
        unsafe {
            if !owns(window, pid) {
                return Err("The editor window closed".into());
            }
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err("Could not allocate editor capture".into());
            }
            let mut dib = Dib {
                dc,
                bitmap: null_mut(),
                old: null_mut(),
                pixels: null_mut(),
            };
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = self.width as i32;
            info.bmiHeader.biHeight = -(self.height as i32);
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            info.bmiHeader.biCompression = BI_RGB;
            dib.bitmap =
                CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut dib.pixels, null_mut(), 0);
            if dib.bitmap.is_null() || dib.pixels.is_null() {
                return Err("Could not allocate window pixels".into());
            }
            dib.old = SelectObject(dc, dib.bitmap);
            if dib.old.is_null() || dib.old as isize == -1 {
                return Err("Could not select window pixels".into());
            }
            // PW_CLIENTONLY | PW_RENDERFULLCONTENT. Never fall back to a screen DC.
            if PrintWindow(window, dc, 3) == 0 || !owns(window, pid) {
                return Err("Windows could not capture this editor window".into());
            }
            GdiFlush();
            let pixels = std::slice::from_raw_parts(
                dib.pixels.cast::<u8>(),
                self.width as usize * self.height as usize * 4,
            );
            if pixels.chunks_exact(4).all(|p| p[..3] == [0, 0, 0]) {
                return Err("Windows returned a blank editor frame".into());
            }
            let rgb = pixels
                .chunks_exact(4)
                .flat_map(|p| [p[2], p[1], p[0]])
                .collect();
            image::RgbImage::from_raw(self.width, self.height, rgb)
                .ok_or("Invalid editor pixels".into())
        }
    }

    pub(super) fn input(
        self,
        pid: u32,
        pointer: (f64, f64),
        buttons: &HashSet<u64>,
        keys: &HashSet<String>,
        action: Input<'_>,
    ) -> Result<(), String> {
        let window = self.hwnd as HWND;
        unsafe {
            if !owns(window, pid) {
                return Err("The editor window closed".into());
            }
            let mut xy = POINT {
                x: pixel(pointer.0, self.width),
                y: pixel(pointer.1, self.height),
            };
            let mut destination = window;
            // Hit test only within the streamed process. CAD canvases and wx controls are child windows.
            for _ in 0..12 {
                let child = ChildWindowFromPointEx(
                    destination,
                    xy,
                    CWP_SKIPINVISIBLE | CWP_SKIPDISABLED | CWP_SKIPTRANSPARENT,
                );
                if child.is_null() || child == destination || !owns(child, pid) {
                    break;
                }
                MapWindowPoints(destination, child, &mut xy, 1);
                destination = child;
            }
            let mouse_state: usize = usize::from(buttons.contains(&1))
                | (usize::from(buttons.contains(&3)) << 1)
                | (usize::from(keys.contains("Shift_L")) << 2)
                | (usize::from(keys.contains("Control_L")) << 3)
                | (usize::from(buttons.contains(&2)) << 4);
            let (message, wparam, lparam) = match action {
                Input::Move => (WM_MOUSEMOVE, mouse_state, pack(xy)),
                Input::Button { button, down } => {
                    let message = match (button, down) {
                        (1, true) => WM_LBUTTONDOWN,
                        (1, false) => WM_LBUTTONUP,
                        (2, true) => WM_MBUTTONDOWN,
                        (2, false) => WM_MBUTTONUP,
                        (3, true) => WM_RBUTTONDOWN,
                        (3, false) => WM_RBUTTONUP,
                        _ => return Err("Invalid editor mouse button".into()),
                    };
                    (message, mouse_state, pack(xy))
                }
                Input::Scroll { delta } => {
                    ClientToScreen(destination, &mut xy);
                    (
                        WM_MOUSEWHEEL,
                        mouse_state | ((-delta * 120) as u16 as usize) << 16,
                        pack(xy),
                    )
                }
                Input::Key { key, down } => {
                    if let Some(focus) = focused_child(window, pid) {
                        destination = focus;
                    }
                    let vk = key_code(key).ok_or("Unsupported Windows editor key")?;
                    let scan = MapVirtualKeyW(vk, 0);
                    let extended = matches!(
                        key,
                        "Delete"
                            | "Insert"
                            | "Left"
                            | "Right"
                            | "Up"
                            | "Down"
                            | "Home"
                            | "End"
                            | "Page_Up"
                            | "Page_Down"
                            | "Super_L"
                    );
                    let flags = 1
                        | (scan << 16)
                        | (u32::from(extended) << 24)
                        | if down { 0 } else { 0xc000_0000 };
                    (
                        if down { WM_KEYDOWN } else { WM_KEYUP },
                        vk as usize,
                        flags as LPARAM,
                    )
                }
            };
            if !owns(destination, pid) || PostMessageW(destination, message, wparam, lparam) == 0 {
                return Err("Windows rejected input to the editor".into());
            }
            Ok(())
        }
    }
}

unsafe fn focused_child(window: HWND, pid: u32) -> Option<HWND> {
    let thread = GetWindowThreadProcessId(window, null_mut());
    if thread == 0 {
        return None;
    }
    let mut thread_info: GUITHREADINFO = zeroed();
    thread_info.cbSize = size_of::<GUITHREADINFO>() as u32;
    if GetGUIThreadInfo(thread, &mut thread_info) == 0 {
        return None;
    }
    let focus = thread_info.hwndFocus;
    (owns(focus, pid) && (focus == window || IsChild(window, focus) != 0)).then_some(focus)
}

fn pixel(value: f64, extent: u32) -> i32 {
    (value * f64::from(extent - 1)).round() as i32
}
fn pack(point: POINT) -> LPARAM {
    (point.x as u16 as u32 | ((point.y as u16 as u32) << 16)) as LPARAM
}

fn key_code(key: &str) -> Option<u32> {
    if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() {
        return Some(key.as_bytes()[0].to_ascii_uppercase().into());
    }
    if let Some(n) = key
        .strip_prefix('F')
        .and_then(|s| s.parse::<u32>().ok())
        .filter(|n| (1..=24).contains(n))
    {
        return Some(0x6f + n);
    }
    Some(match key {
        "BackSpace" => 0x08,
        "Tab" => 0x09,
        "Return" => 0x0d,
        "Shift_L" => 0x10,
        "Control_L" => 0x11,
        "Alt_L" => 0x12,
        "Escape" => 0x1b,
        "space" => 0x20,
        "Page_Up" => 0x21,
        "Page_Down" => 0x22,
        "End" => 0x23,
        "Home" => 0x24,
        "Left" => 0x25,
        "Up" => 0x26,
        "Right" => 0x27,
        "Down" => 0x28,
        "Insert" => 0x2d,
        "Delete" => 0x2e,
        "Super_L" => 0x5b,
        "semicolon" => 0xba,
        "equal" => 0xbb,
        "comma" => 0xbc,
        "minus" => 0xbd,
        "period" => 0xbe,
        "slash" => 0xbf,
        "grave" => 0xc0,
        "bracketleft" => 0xdb,
        "backslash" => 0xdc,
        "bracketright" => 0xdd,
        "apostrophe" => 0xde,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_stream_captures_and_controls_only_its_own_window() {
        struct Scratch(HWND);
        impl Drop for Scratch {
            fn drop(&mut self) {
                unsafe {
                    DestroyWindow(self.0);
                }
            }
        }
        // The built-in static control paints an opaque white rectangle without
        // a message loop. Keep it offscreen and leave the foreground app alone.
        const SS_WHITERECT: u32 = 6;
        let scratch = Scratch(unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                windows_sys::core::w!("STATIC"),
                std::ptr::null(),
                WS_POPUP | SS_WHITERECT,
                -20000,
                -20000,
                320,
                200,
                null_mut(),
                null_mut(),
                null_mut(),
                std::ptr::null(),
            )
        });
        assert!(!scratch.0.is_null());
        unsafe {
            ShowWindow(scratch.0, SW_SHOWNOACTIVATE);
        }
        let pid = std::process::id();
        let window = Window {
            hwnd: scratch.0 as usize,
            width: 320,
            height: 200,
        };
        assert!(window.capture(0).is_err());
        let frame = window.capture(pid).unwrap();
        assert_eq!(frame.dimensions(), (320, 200));
        assert_ne!(frame.get_pixel(160, 100).0, [0, 0, 0]);
        let send = |owner, action| {
            window.input(owner, (0.5, 0.5), &HashSet::new(), &HashSet::new(), action)
        };
        assert!(send(0, Input::Move).is_err());
        for (action, message) in [
            (
                Input::Button {
                    button: 1,
                    down: true,
                },
                WM_LBUTTONDOWN,
            ),
            (
                Input::Button {
                    button: 1,
                    down: false,
                },
                WM_LBUTTONUP,
            ),
            (
                Input::Key {
                    key: "Return",
                    down: true,
                },
                WM_KEYDOWN,
            ),
            (
                Input::Key {
                    key: "Return",
                    down: false,
                },
                WM_KEYUP,
            ),
        ] {
            send(pid, action).unwrap();
            let mut msg: MSG = unsafe { zeroed() };
            assert_ne!(
                unsafe { PeekMessageW(&mut msg, scratch.0, message, message, PM_REMOVE) },
                0
            );
        }
    }
}
