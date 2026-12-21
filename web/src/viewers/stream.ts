import "../stream-playback.js";
import { t } from "../i18n";
import type { ViewerHostApi } from "../app";

export type StreamApp = "Browser" | "KiCad" | "SolidCraft";
type Profile = { width: number; height: number; fps: number; kbps: number };
type Limits = Profile & { quality: number; idle: number; adaptive: boolean; pause: boolean; sharp: boolean };
const DEFAULT: Limits = { width: 1920, height: 1080, fps: 30, kbps: 8000, quality: 80, idle: 700, adaptive: true, pause: true, sharp: true };
const PRESETS = {
  automatic: DEFAULT,
  data_saver: { ...DEFAULT, width: 960, height: 540, fps: 15, kbps: 1200, quality: 65 },
  balanced: { ...DEFAULT, width: 1600, height: 900, kbps: 5000, quality: 78 },
  responsive: { ...DEFAULT, width: 1600, height: 900, fps: 60, quality: 72 },
  high_quality: { ...DEFAULT, width: 2560, height: 1440, fps: 60, kbps: 16000, quality: 92 },
};
const LABELS = () => ({
  automatic: t("native.stream.automatic", "Automatic"),
  data_saver: t("native.stream.datasaver", "Data saver"),
  balanced: t("native.stream.balanced", "Balanced"),
  responsive: t("native.stream.responsive", "Responsive"),
  high_quality: t("native.stream.highquality", "High quality"),
  custom: t("native.stream.custom", "Custom"),
});
type Preset = keyof ReturnType<typeof LABELS>;
const BOUNDS = {
  width: [160, 3840], height: [120, 2160], fps: [1, 60], kbps: [128, 100_000], quality: [15, 95], idle: [100, 10_000],
} as const;
type Numeric = keyof typeof BOUNDS;
type Preferences = { preset: Preset; custom: Limits };
function preferences(app: StreamApp): Preferences {
  const fallback: Preferences = { preset: "automatic", custom: { ...DEFAULT } };
  try {
    const saved = JSON.parse(localStorage.getItem(`backplane.stream.${app}`) ?? "null");
    if (!saved || !Object.hasOwn(LABELS(), saved.preset)) return fallback;
    fallback.preset = saved.preset;
    for (const key of Object.keys(BOUNDS) as Numeric[]) {
      const [min, max] = BOUNDS[key];
      if (typeof saved.custom?.[key] === "number" && Number.isFinite(saved.custom[key])) {
        fallback.custom[key] = Math.round(Math.min(max, Math.max(min, saved.custom[key])));
      }
    }
    for (const key of ["adaptive", "pause", "sharp"] as const) {
      if (typeof saved.custom?.[key] === "boolean") fallback.custom[key] = saved.custom[key];
    }
  } catch { /* Preferences are optional when browser storage is blocked. */ }
  return fallback;
}

export class StreamPolicy {
  prefs: Preferences;
  private input = -Infinity;
  private change = -Infinity;
  private speed = 0;
  private lastSample = -Infinity;
  private bytes = 0;

  constructor(readonly app: StreamApp) { this.prefs = preferences(app); }
  interact(): void { this.input = performance.now(); }
  background(): void { this.change = performance.now(); }
  received(bytes: number, duration: number): void {
    this.bytes = bytes;
    if (bytes < 4096) return;
    const speed = Math.max(64, Math.min(100000, 8 * bytes / Math.max(1, duration)));
    const weight = speed < this.speed ? 0.75 : 0.125;
    this.speed = performance.now() - this.lastSample > 10000 ? speed : this.speed * (1 - weight) + speed * weight;
    this.lastSample = performance.now();
  }
  get limits(): Limits { return this.prefs.preset === "custom" ? this.prefs.custom : PRESETS[this.prefs.preset]; }
  plan(hidden: boolean, now = performance.now()) {
    const l = this.limits;
    if (hidden && l.pause) return null;
    const active = !hidden && now - this.input < 850;
    const changing = !hidden && now - this.change < 550;
    const kbps = now - this.lastSample > 10000 ? l.kbps : Math.max(128, Math.min(l.kbps, Math.floor(this.speed * .8)));
    const [linkScale, linkFps, reduction] = kbps <= 500 ? [.4, 10, 24] : kbps <= 1200 ? [.55, 15, 18] : kbps <= 3000 ? [.75, 24, 10] : [1, 60, 0];
    const sharp = !hidden && !active && !changing && l.sharp;
    const scale = sharp ? 1 : linkScale;
    const fps = Math.min(l.fps, linkFps, hidden || (l.adaptive && !active && !changing) ? 2 : l.adaptive && !active ? 12 : 60);
    return {
      profile: { width: Math.max(160, Math.round(l.width * scale)), height: Math.max(120, Math.round(l.height * scale)), fps, kbps },
      quality: Math.max(15, l.quality - (sharp ? 0 : reduction)),
      interval: Math.ceil(Math.max(hidden || (l.adaptive && !active && !changing) ? l.idle : 1000 / fps, this.bytes * 8 / kbps)),
      maxBytes: Math.max(1024, Math.min(8 << 20, Math.floor(kbps * l.idle / 8))),
    };
  }
}

let turn = { urls: "", username: "", credential: "" };

function turnServers(): RTCIceServer[] {
  const urls = turn.urls.trim();
  if (!/^turns?:[^\s]+$/i.test(urls) || !turn.username || !turn.credential) return [];
  return [{ ...turn, urls }];
}

export function qualityMenu(policy: StreamPolicy, changed: () => void, reconnect?: () => void): HTMLElement {
  const field = document.createElement("div");
  const select = document.createElement("select");
  const custom = document.createElement("div");
  select.className = "bp-v-select";
  const title = t("native.stream.quality", "Stream quality");
  select.setAttribute("aria-label", title);
  field.append(title + " ", select, custom);
  for (const [value, label] of Object.entries(LABELS())) select.add(new Option(label, value));
  select.value = policy.prefs.preset;
  function update() {
    custom.hidden = policy.prefs.preset !== "custom";
    try { localStorage.setItem(`backplane.stream.${policy.app}`, JSON.stringify(policy.prefs)); } catch { /* Keep the session setting. */ }
    changed();
  }
  select.onchange = () => { policy.prefs.preset = select.value as Preset; update(); };
  const labels = {
    width: t("native.stream.maxwidth", "Maximum width"),
    height: t("native.stream.maxheight", "Maximum height"),
    fps: t("native.stream.maxfps", "Maximum FPS"),
    kbps: t("native.stream.maxbitrate", "Bandwidth limit (kbps)"),
    quality: t("native.stream.imagequality", "JPEG quality"),
    idle: t("native.stream.idlecheck", "Idle check (ms)"),
  };
  for (const key of Object.keys(BOUNDS) as Numeric[]) {
    const row = document.createElement("label");
    const input = document.createElement("input");
    const [min, max] = BOUNDS[key];
    input.type = "number";
    input.min = String(min);
    input.max = String(max);
    input.value = String(policy.prefs.custom[key]);
    input.onchange = () => {
      const value = input.valueAsNumber;
      if (Number.isFinite(value)) policy.prefs.custom[key] = Math.min(max, Math.max(min, Math.round(value)));
      input.value = String(policy.prefs.custom[key]);
      update();
    };
    row.append(labels[key] + " ", input);
    custom.append(row, document.createElement("br"));
  }
  for (const [key, caption] of [
    ["adaptive", t("native.stream.adaptivefps", "Adaptive frame rate")],
    ["pause", t("native.stream.pausehidden", "Pause when hidden")],
    ["sharp", t("native.stream.sharpenidle", "Sharp frames when idle")],
  ] as const) {
    const row = document.createElement("label");
    const input = document.createElement("input");
    input.type = "checkbox";
    input.checked = policy.prefs.custom[key];
    input.onchange = () => { policy.prefs.custom[key] = input.checked; update(); };
    row.append(input, caption);
    custom.append(row, document.createElement("br"));
  }
  if (reconnect) {
    for (const [key, caption] of [
      ["urls", t("native.stream.turnserver", "TURN server")],
      ["username", t("native.stream.turnusername", "TURN username")],
      ["credential", t("native.stream.turnpassword", "TURN password")],
    ] as const) {
      const row = document.createElement("label");
      const input = document.createElement("input");
      input.type = key === "credential" ? "password" : "text";
      input.autocomplete = "off";
      input.value = turn[key];
      input.onchange = () => {
        turn = { ...turn, [key]: input.value };
        reconnect();
      };
      row.append(caption + " ", input);
      custom.append(row, document.createElement("br"));
    }
  }
  custom.hidden = policy.prefs.preset !== "custom";
  return field;
}

type Hub = ViewerHostApi["hub"];
type Source = ({owner: string} | {session: string}) & {link?: string};
export class RemoteVideo {
  private current?: {id: string; abort: AbortController; player?: Awaited<ReturnType<typeof BackplanePlayback.start>>; timer?: ReturnType<typeof setTimeout>};
  failed = false;

  constructor(
    private hub: Hub,
    readonly video: HTMLVideoElement,
    private profile: () => Profile | undefined,
    private onReady: (ready: boolean) => void,
  ) {
    video.addEventListener("playing", () => { if (this.current) this.onReady(true); });
  }

  update(source: Source): void {
    const profile = this.profile();
    if (!profile) { this.stop(source); return; }
    if (this.current || this.failed || !this.hub.hasFeature?.("editorStream") || typeof RTCPeerConnection === "undefined") return;
    const current = { id: Array.from(crypto.getRandomValues(new Uint8Array(16)), v => v.toString(16).padStart(2, "0")).join(""), abort: new AbortController() } as NonNullable<RemoteVideo["current"]>;
    this.current = current;
    const rpc = <T>(fields: Record<string, unknown>) => this.hub.rpc<T>("editor.stream.video", { ...source, video: current.id, ...fields }, 3500);
    const fail = () => {
      if (this.current !== current) return;
      this.failed = true;
      this.stop(source);
    };
    const renew = async () => {
      const profile = this.profile();
      if (this.current !== current) return;
      if (!profile) { this.stop(source); return; }
      try { await rpc({ op: "renew", profile }); } catch { fail(); return; }
      if (this.current === current) current.timer = setTimeout(renew, 800);
    };
    current.timer = setTimeout(() => { if (this.video.readyState < 2) fail(); }, 5000);
    void BackplanePlayback.start(
      this.video,
      async offer => (await rpc<{answer: RTCSessionDescriptionInit}>({ op: "offer", profile, offer })).answer,
      { signal: current.abort.signal, iceServers: turnServers(), onState: state => { if (state === "failed") fail(); } },
    ).then(player => {
      if (this.current !== current) { player.close(); return; }
      current.player = player;
      clearTimeout(current.timer);
      current.timer = setTimeout(renew, 800);
      setTimeout(() => { if (this.current === current && this.video.readyState < 2) fail(); }, 4500);
    }, fail);
  }

  stop(source: Source): void {
    const current = this.current;
    if (!current) return;
    this.current = undefined;
    current.abort.abort();
    clearTimeout(current.timer);
    current.player?.close();
    this.video.srcObject = null;
    this.onReady(false);
    void this.hub.rpc("editor.stream.video", { ...source, video: current.id, op: "stop" }, 2500).catch(() => {});
  }
}
