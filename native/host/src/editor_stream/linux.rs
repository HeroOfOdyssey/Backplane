use super::{random, valid_key, HEIGHT, WIDTH};
use crate::proc::{tokio_cmd, Kind};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde_json::Value;
use std::{
    collections::{hash_map::DefaultHasher, HashSet},
    fs,
    hash::Hasher,
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Output, Stdio},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::{Child, Command},
    time::timeout,
};

#[cfg(test)]
use {
    super::{encode, json, FrameOptions, STANDARD},
    std::hash::Hash,
};
struct AuthDir(PathBuf);

impl Drop for AuthDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) struct Display {
    state: InputState,
    name: String,
    server: Child,
    auth: AuthDir,
}

impl Drop for Display {
    fn drop(&mut self) {
        if let Some(pid) = self.server.id() {
            let _ = crate::plat::proc::kill(pid, crate::plat::proc::TERM);
        }
    }
}

/// Xauthority wire format. FamilyWild lets localhost transports share the same cookie.
/// The server's initial copy has an empty display number. The client copy is made after -displayfd.
fn cookie(path: &Path, number: &str, secret: &[u8]) -> Result<(), String> {
    let mut record = u16::MAX.to_be_bytes().to_vec();
    for value in [
        b"".as_slice(),
        number.as_bytes(),
        b"MIT-MAGIC-COOKIE-1",
        secret,
    ] {
        record.extend((value.len() as u16).to_be_bytes());
        record.extend(value);
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .and_then(|mut file| file.write_all(&record))
        .map_err(|e| format!("Could not write display credentials: {e}"))
}

fn tool(prog: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| {
        std::env::split_paths(&path).any(|dir| {
            fs::metadata(dir.join(prog))
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
    })
}

#[derive(Default)]
struct InputState {
    focused: bool,
    keys: HashSet<String>,
    buttons: HashSet<u64>,
}

const TOOLS: &[&str] = &["Xvfb", "xdotool"];

pub(super) fn available() -> bool {
    TOOLS.iter().all(|program| tool(program))
}
pub(super) fn unavailable() -> &'static str {
    "Editor streaming requires Xvfb and xdotool on the Linux hub"
}

impl Display {
    pub(super) async fn start(home: &Path) -> Result<Self, String> {
        let nonce = URL_SAFE_NO_PAD.encode(random::<18>()?);
        let dir = home.join(format!("editor-stream-{nonce}"));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&dir)
            .map_err(|e| format!("Could not create a display directory: {e}"))?;
        let auth = AuthDir(dir);
        let secret = random::<16>()?;
        let server_cookie = auth.0.join("server");
        cookie(&server_cookie, "", &secret)?;
        let mut command = tokio_cmd(Kind::Local, "Xvfb");
        command
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                "1280x800x24",
                "-nolisten",
                "tcp",
                "-noreset",
                "-auth",
            ])
            .arg(server_cookie)
            .arg("-fbdir")
            .arg(&auth.0)
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut server = command
            .spawn()
            .map_err(|e| format!("Could not start Xvfb: {e}"))?;
        let stdout = server
            .stdout
            .take()
            .ok_or("Could not read Xvfb display number")?;
        let mut line = String::new();
        timeout(
            Duration::from_secs(5),
            BufReader::new(stdout).read_line(&mut line),
        )
        .await
        .map_err(|_| "Xvfb did not become ready")?
        .map_err(|e| e.to_string())?;
        let number = line
            .trim()
            .parse::<u16>()
            .map_err(|_| "Xvfb did not provide a display number")?;
        cookie(&auth.0.join("client"), &number.to_string(), &secret)?;
        Ok(Self {
            state: InputState::default(),
            name: format!(":{number}"),
            server,
            auth,
        })
    }

    pub(super) fn env(&self, command: &mut Command) {
        command
            .env("DISPLAY", &self.name)
            .env("XAUTHORITY", self.auth.0.join("client"))
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env("GDK_BACKEND", "x11")
            .env("WINIT_UNIX_BACKEND", "x11")
            .env_remove("SDL_VIDEODRIVER")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .env_remove("XDG_SESSION_TYPE");
    }

    async fn run(&self, program: &str, args: &[&str]) -> Result<Output, String> {
        let mut command = tokio_cmd(Kind::Local, program);
        self.env(&mut command);
        command.args(args).kill_on_drop(true).stdin(Stdio::null());
        let output = timeout(Duration::from_secs(3), command.output())
            .await
            .map_err(|_| format!("{program} did not respond"))?
            .map_err(|e| format!("Could not start {program}: {e}"))?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(format!("{program} could not access the editor display"))
        }
    }
}

impl Display {
    pub(super) fn dimensions(&self) -> (u32, u32) {
        (WIDTH, HEIGHT)
    }
    pub(super) fn scratch(&self) -> &Path {
        &self.auth.0
    }
    pub(super) fn is_running(&mut self) -> bool {
        matches!(self.server.try_wait(), Ok(None))
    }

    pub(super) async fn release_input(&mut self, _pid: u32) {
        let mut args = Vec::new();
        for key in self.state.keys.drain() {
            args.extend(["keyup".into(), key]);
        }
        for button in self.state.buttons.drain() {
            args.extend(["mouseup".into(), button.to_string()]);
        }
        if !args.is_empty() {
            let args: Vec<_> = args.iter().map(String::as_str).collect();
            let _ = self.run("xdotool", &args).await;
        }
    }

    async fn focus(&mut self) -> Result<(), String> {
        if self.state.focused {
            return Ok(());
        }
        let output = self
            .run("xdotool", &["search", "--onlyvisible", "--name", "."])
            .await?;
        let windows = std::str::from_utf8(&output.stdout).map_err(|e| e.to_string())?;
        let window = windows
            .lines()
            .find(|window| window.parse::<u64>().is_ok())
            .ok_or("Editor window has not opened yet")?;
        self.run("xdotool", &["windowfocus", window]).await?;
        self.state.focused = true;
        // The editor is the only window on this X server. Leave dialogs at their original size.
        if windows.lines().count() == 1 {
            let _ = self
                .run(
                    "xdotool",
                    &[
                        "windowmove",
                        window,
                        "0",
                        "0",
                        "windowsize",
                        window,
                        &WIDTH.to_string(),
                        &HEIGHT.to_string(),
                    ],
                )
                .await;
        }
        Ok(())
    }

    pub(super) async fn capture(
        &mut self,
        _pid: u32,
        skip: impl FnOnce(u64, u32, u32) -> bool + Send + 'static,
    ) -> Result<Option<(u64, image::RgbImage)>, String> {
        if self.focus().await.is_err() {
            return Ok(None);
        }
        let path = self.auth.0.join("Xvfb_screen0");
        tokio::task::spawn_blocking(move || {
            read_frame(&path, |content| skip(content, WIDTH, HEIGHT))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub(super) async fn input(&mut self, _pid: u32, p: &Value) -> Result<(), String> {
        self.focus().await?;
        let mut args = Vec::<String>::new();
        if let (Some(x), Some(y)) = (p["x"].as_f64(), p["y"].as_f64()) {
            if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
                return Err("Invalid editor pointer coordinates".into());
            }
            args.extend([
                "mousemove".into(),
                (x * f64::from(WIDTH - 1)).round().to_string(),
                (y * f64::from(HEIGHT - 1)).round().to_string(),
            ]);
        }
        let kind = p["kind"].as_str().unwrap_or("");
        match kind {
            "move" if args.is_empty() => return Err("Missing editor pointer coordinates".into()),
            "move" => {}
            "down" | "up" => {
                let button = p["button"]
                    .as_u64()
                    .filter(|b| (1..=3).contains(b))
                    .ok_or("Invalid editor mouse button")?;
                let command = if kind == "down" {
                    self.state.buttons.insert(button);
                    "mousedown"
                } else {
                    self.state.buttons.remove(&button);
                    "mouseup"
                };
                args.extend([command.into(), button.to_string()]);
            }
            "scroll" => {
                let delta = p["delta"].as_f64().unwrap_or(0.0);
                if delta == 0.0 {
                    return Ok(());
                }
                args.extend([
                    "click".into(),
                    "--repeat".into(),
                    delta.abs().ceil().clamp(1.0, 6.0).to_string(),
                    "--delay".into(),
                    "10".into(),
                    if delta < 0.0 { "4".into() } else { "5".into() },
                ]);
            }
            "keyDown" | "keyUp" => {
                let key = p["key"]
                    .as_str()
                    .filter(|k| !k.is_empty() && k.len() <= 48 && valid_key(k))
                    .ok_or("Invalid editor key")?;
                let command = if kind == "keyDown" {
                    self.state.keys.insert(key.into());
                    "keydown"
                } else {
                    self.state.keys.remove(key);
                    "keyup"
                };
                args.extend([command.into(), key.into()]);
            }
            _ => return Err("Unknown editor input".into()),
        }
        let args: Vec<_> = args.iter().map(String::as_str).collect();
        self.run("xdotool", &args).await?;
        Ok(())
    }
}

/// Xvfb stores each screen in XWD format. Its header and color table are big-endian,
/// while the pixel byte order is recorded in the header. GUI windows render directly
/// into this private file, so paused sessions require no capture subprocess.
fn read_frame(
    path: &Path,
    skip: impl FnOnce(u64) -> bool,
) -> Result<Option<(u64, image::RgbImage)>, String> {
    let mut file =
        fs::File::open(path).map_err(|e| format!("Could not read the editor framebuffer: {e}"))?;
    let mut header = [0; 100];
    file.read_exact(&mut header)
        .map_err(|_| "Incomplete editor framebuffer header")?;
    let words: Vec<_> = header
        .chunks_exact(4)
        .map(|v| u32::from_be_bytes(v.try_into().unwrap()))
        .collect();
    let (header_bytes, byte_order, colors) = (words[0], words[7], words[19]);
    let valid = (100..=4096).contains(&header_bytes)
        && colors <= 4096
        && byte_order <= 1
        && words[1..=6] == [7, 2, 24, WIDTH, HEIGHT, 0]
        && words[11..=16] == [32, WIDTH * 4, 4, 0xff0000, 0xff00, 0xff];
    if !valid {
        return Err("Unsupported editor framebuffer format".into());
    }
    use std::io::{Seek, SeekFrom};
    file.seek(SeekFrom::Start(u64::from(header_bytes + colors * 12)))
        .map_err(|_| "Invalid framebuffer offset")?;
    let mut pixels = vec![0; (WIDTH * HEIGHT * 4) as usize];
    file.read_exact(&mut pixels)
        .map_err(|_| "Incomplete editor framebuffer")?;
    let mut content = DefaultHasher::new();
    content.write(&pixels);
    let content = content.finish();

    if skip(content) {
        return Ok(None);
    }
    let mut rgb = Vec::with_capacity((WIDTH * HEIGHT * 3) as usize);
    for pixel in pixels.chunks_exact(4) {
        let value = if byte_order == 0 {
            [pixel[2], pixel[1], pixel[0]]
        } else {
            [pixel[1], pixel[2], pixel[3]]
        };
        rgb.extend_from_slice(&value);
    }
    let image = image::RgbImage::from_raw(WIDTH, HEIGHT, rgb)
        .ok_or("Invalid editor framebuffer dimensions")?;
    Ok(Some((content, image)))
}

#[cfg(test)]
fn snapshot(path: &Path, options: FrameOptions, previous: &str) -> Result<Value, String> {
    let mut frame = Value::Null;
    let image = read_frame(path, |content| {
        let mut hash = DefaultHasher::new();
        (
            content,
            options.quality,
            options.max_width,
            options.max_height,
            options.max_bytes,
        )
            .hash(&mut hash);
        let revision = format!("{:016x}", hash.finish());
        frame = json!({"revision":revision,"contentRevision":format!("{content:016x}"),"width":WIDTH,"height":HEIGHT});
        revision == previous
    })?;
    let Some((_, image)) = image else {
        return Ok(frame);
    };

    let jpeg = encode(image::DynamicImage::ImageRgb8(image), options)
        .ok_or("Could not encode the editor frame")?;
    frame["jpeg"] = json!(STANDARD.encode(jpeg));
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn editor_stream_private_display_draws_and_deduplicates() {
        if !["Xvfb", "xdotool", "xsetroot", "xdpyinfo"]
            .iter()
            .all(|p| tool(p))
        {
            eprintln!(
                "Editor X11 smoke test skipped: Xvfb, xdotool, xsetroot or xdpyinfo unavailable"
            );
            return;
        }
        let nonce = URL_SAFE_NO_PAD.encode(random::<18>().unwrap());
        let base = std::env::var_os("BP_TMP")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let scratch = base.join(format!("bp-editor-test-{nonce}"));
        fs::DirBuilder::new().mode(0o700).create(&scratch).unwrap();
        let scratch = AuthDir(scratch);
        let display = Display::start(&scratch.0).await.unwrap();
        display.run("xdpyinfo", &[]).await.unwrap();

        let mut unauthorized = tokio_cmd(Kind::Local, "xdpyinfo");
        display.env(&mut unauthorized);
        let status = unauthorized
            .env("XAUTHORITY", "/dev/null")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .unwrap();
        assert!(!status.success());

        display
            .run("xsetroot", &["-solid", "#ff0080"])
            .await
            .unwrap();
        display
            .run("xdotool", &["mousemove", "80", "40"])
            .await
            .unwrap();
        let location = display
            .run("xdotool", &["getmouselocation", "--shell"])
            .await
            .unwrap();
        let location = String::from_utf8(location.stdout).unwrap();
        assert!(location.contains("X=80\n") && location.contains("Y=40\n"));

        let framebuffer = display.scratch().join("Xvfb_screen0");
        let options = FrameOptions {
            max_width: 320,
            max_height: 200,
            ..FrameOptions::default()
        };
        let first = snapshot(&framebuffer, options, "").unwrap();
        let jpeg = STANDARD.decode(first["jpeg"].as_str().unwrap()).unwrap();
        let image = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
            .unwrap()
            .into_rgb8();
        let center = image.get_pixel(160, 100).0;
        assert!(center[0] > 245 && center[1] < 10 && (118..=138).contains(&center[2]));
        let revision = first["revision"].as_str().unwrap();
        assert!(snapshot(&framebuffer, options, revision).unwrap()["jpeg"].is_null());

        let sharper = FrameOptions {
            quality: options.quality + 1,
            ..options
        };
        let refreshed = snapshot(&framebuffer, sharper, revision).unwrap();
        assert!(!refreshed["jpeg"].is_null());
        assert_eq!(refreshed["contentRevision"], first["contentRevision"]);

        display.run("xsetroot", &["-solid", "black"]).await.unwrap();
        let second = snapshot(&framebuffer, options, revision).unwrap();
        assert_ne!(second["contentRevision"], first["contentRevision"]);
    }
}

pub(super) fn kicad_program(_cli: &str, _program: &str) -> Option<PathBuf> {
    None
}
