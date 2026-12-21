import type { ViewerHostApi } from "../app";
import { t } from "../i18n";
import { qualityMenu, RemoteVideo, StreamPolicy } from "./stream";

export type EditorTarget = {
  editor: "kicad" | "solidcraft"; project: string; file: string; link?: string;
};
type Hub = ViewerHostApi["hub"];
const sessions = new Map<string, string>();

function keysym(event: KeyboardEvent): string | undefined {
  const map: Record<string, string> = {
    " ": "space", Enter: "Return", Escape: "Escape", Backspace: "BackSpace",
    Tab: "Tab", Delete: "Delete", Insert: "Insert", PageUp: "Page_Up", PageDown: "Page_Down",
    ArrowLeft: "Left", ArrowRight: "Right", ArrowUp: "Up", ArrowDown: "Down",
    Home: "Home", End: "End", "-": "minus", "=": "equal", ";": "semicolon",
    "[": "bracketleft", "]": "bracketright", "\\": "backslash", "'": "apostrophe",
    ",": "comma", ".": "period", "/": "slash", "`": "grave",
    Shift: "Shift_L", Control: "Control_L", Alt: "Alt_L", Meta: "Super_L",
  };
  if (event.code.startsWith("Key") && /^[A-Z]$/.test(event.code.slice(3))) return event.code.slice(3).toLowerCase();
  if (/^Digit[0-9]$/.test(event.code)) return event.code.slice(5);
  return map[event.key] ?? (/^F(?:[1-9]|1[0-2])$/.test(event.key) ? event.key : undefined);
}

export function mountEditorStream(parent: HTMLElement, hub: Hub, target: EditorTarget, exit: () => void) {
  const app = target.editor === "kicad" ? "KiCad" : "SolidCraft";
  const policy = new StreamPolicy(app);
  const key = [target.link, target.project, target.file, hub.hello?.epoch].join("\0");
  let session = "";
  let stopped = false;
  let playing = false;
  let revision = "";
  let displayRevision = "";
  let lastRequest = -Infinity;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let pending = false;
  const pressedKeys = new Set<string>();
  const pressedButtons = new Set<number>();
  let operations = Promise.resolve();
  let pendingMove: Record<string, unknown> | undefined;
  let moveQueued = false;

  const cover = document.createElement("div");
  cover.className = "bp-editor-stream";
  cover.tabIndex = 0;
  const picture = document.createElement("img");
  picture.draggable = false;
  picture.hidden = true;
  picture.alt = app;
  const video = document.createElement("video");
  video.hidden = true;
  video.setAttribute("aria-label", app);
  const status = document.createElement("span");
  status.setAttribute("role", "status");
  status.textContent = t("web.browser.loading", "Loading screen…");

  const details = document.createElement("details");
  details.className = "bp-editor-stream-controls";
  const summary = document.createElement("summary");
  summary.textContent = t("native.stream.modestream", "Stream from hub");
  const back = document.createElement("button");
  back.type = "button";
  back.textContent = t("web.viewer.title", "Viewer");
  back.onclick = exit;
  details.append(summary, qualityMenu(policy, schedule, () => {
    remote.failed = false;
    remote.stop(source());
    schedule();
  }), back);
  cover.append(picture, video, status, details);
  parent.append(cover);

  function source() { return { session, link: target.link }; }
  const remote = new RemoteVideo(hub, video, () => policy.plan(document.hidden)?.profile, ready => {
    playing = ready;
    video.hidden = !ready;
    picture.hidden = ready || !picture.src;
    if (ready) status.textContent = "";
    else if (!stopped) schedule();
  });

  function schedule(): void {
    clearTimeout(timer);
    if (stopped || !session) return;
    remote.update(source());
    const plan = policy.plan(document.hidden);
    if (!plan || playing || pending) return;
    timer = setTimeout(frame, Math.max(0, lastRequest + plan.interval - performance.now()));
  }

  async function frame(): Promise<void> {
    const plan = policy.plan(document.hidden);
    if (stopped || !plan || playing || pending) return;
    lastRequest = performance.now();
    pending = true;
    try {
      const result = await hub.rpc<{ jpeg?: string; revision?: string; contentRevision?: string }>(
        "editor.stream.frame",
        { ...source(), revision: displayRevision, quality: plan.quality,
          maxWidth: plan.profile.width, maxHeight: plan.profile.height, maxBytes: Math.min(plan.maxBytes, 180000) },
        3000,
      );
      if (stopped) return;
      if (result.contentRevision && result.contentRevision !== revision) policy.background();
      revision = result.contentRevision ?? revision;
      policy.received(Math.floor((result.jpeg?.length ?? 0) * .75), performance.now() - lastRequest);
      if (result.jpeg) {
        picture.src = "data:image/jpeg;base64," + result.jpeg;
        picture.hidden = playing;
        status.textContent = "";
        displayRevision = result.revision ?? displayRevision;
      }
    } catch (error) {
      if (stopped) return;
      status.textContent = error instanceof Error ? error.message : String(error);
      lastRequest = performance.now() + 700;
    } finally {
      pending = false;
      schedule();
    }
  }

  function input(fields: Record<string, unknown>) {
    if (stopped || !session) return;
    policy.interact();
    schedule();
    if (fields.kind === "move") {
      pendingMove = fields;
      if (moveQueued) return;
      moveQueued = true;
      operations = operations.then(() => {
        const move = pendingMove;
        pendingMove = undefined;
        moveQueued = false;
        if (move && !stopped) return hub.rpc("editor.stream.input", { ...source(), ...move }, 3000).then(() => {});
      }).catch(() => {});
      return;
    }
    operations = operations.then(() => hub.rpc("editor.stream.input", { ...source(), ...fields }, 3000)).then(() => {}, () => {});
  }

  function coords(event: MouseEvent) {
    const frame = playing ? video : picture;
    const width = playing ? video.videoWidth : picture.naturalWidth;
    const height = playing ? video.videoHeight : picture.naturalHeight;
    if (!width || !height) return;
    const rect = frame.getBoundingClientRect();
    const scale = Math.min(rect.width / width, rect.height / height);
    if (scale <= 0) return;
    const w = scale * width, h = scale * height;
    const x = (event.clientX - rect.left - (rect.width - w) / 2) / w;
    const y = (event.clientY - rect.top - (rect.height - h) / 2) / h;
    if (!pressedButtons.size && (x < 0 || x > 1 || y < 0 || y > 1)) return;
    return { x: Math.max(0, Math.min(1, x)), y: Math.max(0, Math.min(1, y)) };
  }
  const mediaTarget = (e: Event) => e.target === video || e.target === picture;
  cover.onpointerdown = e => {
    if (!mediaTarget(e)) return;
    const point = coords(e);
    if (!point || e.button > 2) return;
    e.preventDefault();
    cover.focus();
    cover.setPointerCapture(e.pointerId);
    const button = e.button + 1;
    pressedButtons.add(button);
    input({ kind: "down", button, ...point });
  };
  cover.onpointerup = e => {
    const button = e.button + 1;
    if (!pressedButtons.has(button)) return;
    input({ kind: "up", button, ...coords(e) });
    pressedButtons.delete(button);
  };
  cover.onpointermove = e => {
    if (!mediaTarget(e) && !pressedButtons.size) return;
    const point = coords(e);
    if (point) input({ kind: "move", ...point });
  };
  cover.oncontextmenu = e => { if (mediaTarget(e)) e.preventDefault(); };
  cover.addEventListener("wheel", e => {
    if (!mediaTarget(e)) return;
    const point = coords(e);
    if (!point || !e.deltaY) return;
    e.preventDefault();
    input({ kind: "scroll", delta: Math.sign(e.deltaY), ...point });
  }, { passive: false });
  cover.onkeydown = e => {
    if (e.target !== cover) return;
    const key = keysym(e);
    if (!key) return;
    e.preventDefault();
    if (!e.repeat) pressedKeys.add(key);
    input({ kind: "keyDown", key });
  };
  cover.onkeyup = e => {
    const key = keysym(e);
    if (!key || !pressedKeys.delete(key)) return;
    e.preventDefault();
    input({ kind: "keyUp", key });
  };
  function release() {
    for (const key of pressedKeys) input({ kind: "keyUp", key });
    for (const button of pressedButtons) input({ kind: "up", button });
    pressedKeys.clear();
    pressedButtons.clear();
  }
  cover.onblur = release;
  cover.onpointercancel = release;
  const visibility = () => { if (document.hidden) release(); schedule(); };
  document.addEventListener("visibilitychange", visibility);

  void hub.rpc<{session: string}>("editor.stream.start", { ...target, session: sessions.get(key) }).then(result => {
    if (!result.session) throw new Error("Editor session unavailable");
    sessions.set(key, result.session);
    if (stopped) {
      void hub.rpc("editor.stream.stop", { session: result.session, link: target.link }).catch(() => {});
      return;
    }
    session = result.session;
    schedule();
  }).catch(error => { if (!stopped) status.textContent = error instanceof Error ? error.message : String(error); });

  return {
    destroy() {
      release();
      stopped = true;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", visibility);
      remote.stop(source());
      cover.remove();
      if (session) void operations.then(() => hub.rpc("editor.stream.stop", source())).catch(() => {});
    },
  };
}
