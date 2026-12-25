import presets from "../../../assets/kicad/colors/board-profiles.json";

interface Profile { name: string; colors: number[] }
interface Library { contrast?: boolean; selected: number; custom: Profile[] }

const parse = (table: string) => table.split(" ").map(v => parseInt(v, 16));
// Classic follows the current app theme. Saved selections use this same order.
function palette(table: typeof presets.schematic) {
  return [
    parse(table.midnight), parse(table.porcelain), undefined,
    parse(table.synthwave), parse(table.toxic), parse(table.flare),
    parse(table.riso), parse(table.blueprint),
  ];
}
const count = palette(presets).length;
export const hex = (v: number) => "#" + v.toString(16).padStart(6, "0");
export const changed = new EventTarget();

export function decodeProfiles(raw: string | null): Library {
  try {
    const lib: Library & { presetCount?: number } = JSON.parse(raw ?? "{}");
    const oldCount = lib.presetCount ?? 3;
    if (Number.isInteger(oldCount) && oldCount >= 3 && oldCount <= count &&
        Array.isArray(lib.custom) && Number.isInteger(lib.selected) &&
        lib.selected >= 0 && lib.selected < lib.custom.length + oldCount &&
        lib.custom.every(p => typeof p.name === "string" && p.name.trim() &&
          Array.isArray(p.colors) && p.colors.length === 25 &&
          p.colors.every(c => Number.isInteger(c) && c >= 0 && c <= 0xffffff))) {
      const selected = lib.selected < oldCount ? lib.selected : lib.selected + count - oldCount;
      return { selected, custom: lib.custom, ...(lib.contrast === false ? {contrast: false} : {}) };
    }
  } catch { /* corrupt or unavailable storage */ }
  return { selected: 0, custom: [] };
}

function collection(key: string, builtins: (number[] | undefined)[]) {
  function read() {
    try { return decodeProfiles(localStorage.getItem(key)); }
    catch { return decodeProfiles(null); }
  }
  function active(lib: Library) {
    return lib.selected < count ? builtins[lib.selected] : lib.custom[lib.selected - count].colors;
  }
  let library = read();
  let colors = active(library);
  function apply(lib: Library) {
    library = lib;
    colors = active(lib);
    changed.dispatchEvent(new Event("change"));
  }
  if (typeof window !== "undefined" && typeof window.addEventListener === "function") window.addEventListener("storage", e => {
    if (e.key === key || e.key === null) apply(read());
  });
  return {key, builtins, apply, get library() { return library; },
    color: (layer: number, fallback: number) => colors?.[layer] ?? fallback};
}
const boards = collection("backplane.board-colors.v1", palette(presets));
const sheets = collection("backplane.schematic-colors.v1", palette(presets.schematic));
export const boardColor = boards.color;
export const schematicColor = sheets.color;

// Preserve the hue of authored annotations. Only blend toward the more legible
// endpoint when the displayed ink and canvas are close in brightness.
export function schematicInk(rgb: number, bg: number): number {
  if (sheets.library.contrast === false) return rgb;
  const brightness = (c: number) => ((c >> 16) * 299 + ((c >> 8) & 255) * 587 + (c & 255) * 114) / 1000;
  const ink = brightness(rgb), paper = brightness(bg);
  if (Math.abs(ink - paper) >= 110) return rgb;
  const end = paper < 128 ? 255 : 0;
  const blend = (paper + (end ? 110 : -110) - ink) / (end - ink);
  const channel = (v: number) => Math.round(v + (end - v) * blend);
  return (channel(rgb >> 16) << 16) | (channel((rgb >> 8) & 255) << 8) | channel(rgb & 255);
}

function button(label: string, click: () => void) {
  const b = document.createElement("button");
  b.type = "button";
  b.className = "bp-v-btn";
  b.textContent = label;
  b.onclick = click;
  return b;
}
function sample(values: number[], schematic: boolean) {
  const bar = document.createElement("span");
  bar.className = "bp-board-sample";
  bar.style.background = hex(values[24]);
  for (const i of schematic ? [14,6,17] : [12,5,16]) {
    const chip = document.createElement("span");
    chip.style.background = hex(values[i]);
    bar.append(chip);
  }
  return bar;
}

export function boardStylePanel(classic: number[], refresh: () => void, t: (key: string, fallback: string) => string, schematic = false) {
  const store = schematic ? sheets : boards;
  const { builtins, key, apply } = store;
  const preview = (values: number[]) => sample(values, schematic);
  const first = schematic ? [24,14,17,6,2,7,5,12] : [24,12,5,13,16,3,22,23];
  const labels = schematic ? t("schematic.colors.layers", "Page|Sheet fill|Symbol fill|Sheets|Graphics|Notes|Symbols|Pins|Pin names|Pin numbers|Fields|Other fields|Buses|Bus entries|Wires|No connect|Junctions|Labels|Global labels|Hierarchical labels|Sheet names|Sheet files|Sheet pins|Do not populate").split("|") : presets.layers.split(" ");
  labels.push("Canvas");
  const heading = schematic ? t("schematic.colors.title", "Schematic colors") : t("board.colors.title", "Board colors");
  const layerLabels = labels.slice();
  layerLabels[24] = t("board.colors.canvas", "Canvas");
  if (!schematic) layerLabels[23] = t("board.colors.via", "Vias");
  const root = document.createElement("details");
  root.dataset.schematic = String(schematic);
  root.className = "bp-board-colors";
  const title = document.createElement("summary");
  const body = document.createElement("div");
  const error = document.createElement("div");
  error.setAttribute("role", "alert");
  root.append(title, body, error);

  function persist(lib: Library) {
    lib = { ...store.library, ...lib };
    try { localStorage.setItem(key, JSON.stringify({ ...lib, presetCount: count })); }
    catch { error.textContent = schematic ? t("schematic.colors.failed", "Couldn’t save schematic colors") : t("board.colors.failed", "Couldn’t save board colors"); return; }
    apply(lib);
    render();
    refresh();
  }
  function render() {
    const snapshot = store.library;
    const { custom, selected } = snapshot;
    const names = [
      t("board.colors.midnight", "Midnight"),
      t("board.colors.porcelain", "Porcelain"),
      t("board.colors.classic", "Classic"),
      t("board.colors.synthwave", "Synthwave"),
      t("board.colors.toxic", "Toxic"),
      t("board.colors.flare", "Solar Flare"),
      t("board.colors.riso", "Risograph"),
      t("board.colors.blueprint", "Blueprint"),
    ];
    const choices = builtins.map((colors, i) => ({name: names[i], colors: colors ?? classic})).concat(custom);
    const current = choices[selected];
    title.replaceChildren(heading, preview(current.colors));
    body.replaceChildren();
    error.textContent = "";
    choices.forEach((profile, i) => {
      const b = button(profile.name, () => store.library === snapshot ? persist({custom, selected:i}) : render());
      b.setAttribute("aria-label", profile.name);
      b.prepend(preview(profile.colors));
      b.setAttribute("aria-pressed", String(i === selected));
      b.classList.toggle("is-on", i === selected);
      body.append(b);
    });
    if (schematic) {
      const label = document.createElement("label");
      const toggle = document.createElement("input");
      toggle.type = "checkbox";
      toggle.checked = snapshot.contrast !== false;
      toggle.onchange = () => persist({...store.library, contrast:toggle.checked});
      label.append(toggle, t("schematic.colors.contrast", "Improve contrast of file colors"));
      body.append(label);
    }
    body.append(button(t("board.colors.edit", "Customize"), edit));
    if (selected >= count) body.append(button(t("common.delete", "Delete"), () => {
      if (store.library !== snapshot) { render(); return; }
      if (window.confirm(t("board.colors.remove", "Delete profile?"))) persist({ selected: 0, custom: custom.filter((_, i) => i !== selected - count) });
    }));

    function edit() {
      const draft = current.colors.slice();
      const name = document.createElement("input");
      name.placeholder = t("board.colors.name", "Profile name");
      name.setAttribute("aria-label", name.placeholder);
      if (selected >= count) name.value = current.name;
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
        if (store.library !== snapshot) { render(); return; }
        const label = name.value.trim();
        if (!label || Array.from(label).length > 40 || choices.some((p, i) =>
          p.name.toLowerCase() === label.toLowerCase() && (i < count || i !== selected || label !== current.name))) {
          error.textContent = t("board.colors.name.error", "Choose a unique name of 1–40 characters");
          name.focus();
          return;
        }
        const index = selected >= count && label === current.name ? selected : choices.length;
        const updated = custom.slice();
        updated[index - count] = {name:label, colors:draft};
        persist({ selected:index, custom:updated });
      });
      const updateSave = () => {
        save.textContent = selected >= count && name.value.trim() === current.name ? t("board.colors.update", "Update profile") : t("common.save", "Save");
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
