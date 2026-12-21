import presets from "../../../assets/kicad/colors/board-profiles.json";

interface Profile { name: string; colors: number[] }
interface Library { selected: number; custom: Profile[] }

const key = "backplane.board-colors.v1";
const parse = (table: string) => table.split(" ").map(v => parseInt(v, 16));
const midnight = { colors: parse(presets.midnight) };
const porcelain = { colors: parse(presets.porcelain) };
export const hex = (v: number) => "#" + v.toString(16).padStart(6, "0");
export const changed = new EventTarget();

export function decodeProfiles(raw: string | null): Library {
  try {
    const lib: Library = JSON.parse(raw ?? "{}");
    if (Array.isArray(lib.custom) && Number.isInteger(lib.selected) &&
        lib.selected >= 0 && lib.selected < lib.custom.length + 3 &&
        lib.custom.every(p => typeof p.name === "string" && p.name.trim() &&
          Array.isArray(p.colors) && p.colors.length === 25 &&
          p.colors.every(c => Number.isInteger(c) && c >= 0 && c <= 0xffffff))) return lib;
  } catch { /* corrupt or unavailable storage */ }
  return { selected: 0, custom: [] };
}

function read(): Library {
  try { return decodeProfiles(localStorage.getItem(key)); }
  catch { return decodeProfiles(null); }
}
let library = read();
function active() {
  return [midnight, porcelain, undefined, ...library.custom][library.selected]?.colors;
}
let colors = active();
export function boardColor(layer: number, fallback: number): number {
  return colors?.[layer] ?? fallback;
}
function apply(lib: Library) {
  library = lib;
  colors = active();
  changed.dispatchEvent(new Event("change"));
}
if (typeof window !== "undefined") window.addEventListener("storage", e => {
  if (e.key === key || e.key === null) apply(read());
});

function button(label: string, click: () => void) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "bp-v-btn";
  b.textContent = label;
  b.onclick = click;
  return b;
}
function preview(values: number[]) {
  const bar = document.createElement("span");
  bar.className = "bp-board-sample";
  bar.style.background = hex(values[24]);
  for (const i of [12,5,16]) {
    const chip = document.createElement("span");
    chip.style.background = hex(values[i]);
    bar.append(chip);
  }
  return bar;
}
const first = [24,12,5,13,16,3,22,23];
const labels = [...presets.layers.split(" "), "Canvas"];

export function boardStylePanel(classic: number[], refresh: () => void, t: (key: string, fallback: string) => string) {
  const heading = t("board.colors.title", "Board colors");
  const layerLabels = labels.slice();
  layerLabels[24] = t("board.colors.canvas", "Canvas");
  layerLabels[23] = t("board.colors.via", "Vias");
  const root = document.createElement("details");
  root.className = "bp-board-colors";
  const title = document.createElement("summary");
  const body = document.createElement("div");
  const error = document.createElement("div");
  error.setAttribute("role", "alert");
  root.append(title, body, error);

  function persist(lib: Library) {
    try { localStorage.setItem(key, JSON.stringify(lib)); }
    catch { error.textContent = t("board.colors.failed", "Couldn’t save board colors"); return; }
    apply(lib);
    render();
    refresh();
  }
  function render() {
    const snapshot = library;
    const { custom, selected } = snapshot;
    const choices = [
      {name: t("board.colors.midnight", "Midnight"), colors: midnight.colors},
      {name: t("board.colors.porcelain", "Porcelain"), colors: porcelain.colors},
      {name: t("board.colors.classic", "Classic"), colors: classic},
      ...custom,
    ];
    const current = choices[selected];
    title.replaceChildren(heading, preview(current.colors));
    body.replaceChildren();
    error.textContent = "";
    choices.forEach((profile, i) => {
      const b = button(profile.name, () => library === snapshot ? persist({custom, selected:i}) : render());
      b.setAttribute("aria-label", profile.name);
      b.prepend(preview(profile.colors));
      b.setAttribute("aria-pressed", String(i === selected));
      b.classList.toggle("is-on", i === selected);
      body.append(b);
    });
    body.append(button(t("board.colors.edit", "Customize"), edit));
    if (selected >= 3) body.append(button(t("common.delete", "Delete"), () => {
      if (library !== snapshot) { render(); return; }
      if (window.confirm(t("board.colors.remove", "Delete profile?"))) persist({ selected: 0, custom: custom.filter((_, i) => i !== selected - 3) });
    }));

    function edit() {
      const draft = current.colors.slice();
      const name = document.createElement("input");
      name.placeholder = t("board.colors.name", "Profile name");
      name.setAttribute("aria-label", name.placeholder);
      if (selected >= 3) name.value = current.name;
      body.replaceChildren(name);
      const more = document.createElement("details");
      const summary = document.createElement("summary");
      summary.textContent = t("board.colors.other", "More layers");
      more.append(summary);
      for (const i of [...first, ...labels.map((_, i) => i).filter(i => !first.includes(i))]) {
        const label = document.createElement("label");
        const color = document.createElement("input");
        color.type = "color";
        color.value = hex(draft[i]);
        const value = document.createElement("code");
        value.textContent = color.value;
        color.oninput = () => {
          draft[i] = parseInt(color.value.slice(1), 16);
          value.textContent = color.value;
          title.replaceChildren(heading, preview(draft));
        };
        label.append(layerLabels[i], value, color);
        (first.includes(i) ? body : more).append(label);
      }
      const save = button(t("common.save", "Save"), () => {
        if (library !== snapshot) { render(); return; }
        const label = name.value.trim();
        if (!label || Array.from(label).length > 40 || choices.some((p, i) =>
          p.name.toLowerCase() === label.toLowerCase() && (i < 3 || i !== selected || label !== current.name))) {
          error.textContent = t("board.colors.name.error", "Choose a unique name of 1–40 characters");
          name.focus();
          return;
        }
        const index = selected >= 3 && label === current.name ? selected : choices.length;
        const updated = custom.slice();
        updated[index - 3] = {name:label, colors:draft};
        persist({ selected:index, custom:updated });
      });
      const updateSave = () => {
        save.textContent = selected >= 3 && name.value.trim() === current.name ? t("board.colors.update", "Update profile") : t("common.save", "Save");
      };
      name.oninput = updateSave;
      updateSave();
      body.append(more, save, button(t("common.cancel", "Cancel"), render));
      name.focus();
    }
  }
  render();
  return root;
}
