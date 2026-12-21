import { expect, test } from "bun:test";
import presets from "../../assets/kicad/colors/board-profiles.json";
import { decodeProfiles } from "../src/viewers/board-style";
import { aeCanvasBgCss, aeChunkColor, aeLayerSwatchRgb, aePalette } from "../src/viewers/ae-theme";

test("mobile presets and layer ordering match the desktop and browser tables", async () => {
  for (const path of ["mobile/ios/Backplane/BoardProfiles.swift", "mobile/android/app/src/main/java/dev/backplane/mobile/BoardProfiles.kt"]) {
    const source = await Bun.file(new URL("../../" + path, import.meta.url)).text();
    for (const table of Object.values(presets)) expect(source).toContain('"' + table + '"');
  }
  for (const [key, palette] of Object.entries(presets)) {
    if (key === "layers") continue;
    expect(palette.split(" ")).toHaveLength(25);
    const colors = palette.split(" ");
    expect(new Set(colors.slice(5, 13)).size).toBe(8);
    expect(colors[12]).not.toBe(colors[16]);
    expect(palette).toMatch(/^[0-9A-F]{6}( [0-9A-F]{6}){24}$/);
  }
  const board = await Bun.file(new URL("../../native/host/crates/bp-kicad-core/src/board.rs", import.meta.url)).text();
  const order = board.match(/const LAYERS: .*? = (\[.*?\]);/)![1];
  expect(JSON.parse(order)).toEqual([...presets.layers.split(" ").slice(0, 23), "via", "hole"]);
});

test("Midnight applies to boards, including hole fill, with existing alpha and explicit review colors", () => {
  for (const light of [false, true]) {
    const p = aePalette(light);
    expect(aeCanvasBgCss(light, "0|pcb")).toBe("#091523");
    expect(aeLayerSwatchRgb(light, "0|pcb", 24, 0)).toBe(0x091523);
    expect(aeChunkColor(light, "0|pcb", 12, 0, 1, false)).toEqual([0xff8952, p.board[12][1]]);
    expect(aeChunkColor(light, "0|pcb", 5, 0, 1, false)[0]).toBe(0x168cb8);
    expect(aeChunkColor(light, "0|pcb", 12, 123, 0.4, true)).toEqual([123, 0.4]);
    expect(aeChunkColor(light, "8|diff", 27, 123, 0.4, false)).toEqual([123, 0.4]);
    expect(aeChunkColor(light, "1|sch", 12, 0, 1, false)[0]).toBe(p.sch[12][0]);
    expect(aeCanvasBgCss(light, "1|sch")).toBe(p.schBgCss);
    expect(aeCanvasBgCss(light, "2|gerber")).toBe(p.boardBgCss);
    expect(aeCanvasBgCss(light, "5|nets")).toBe(p.boardBgCss);
  }
});

test("discard corrupt, incomplete or out-of-range saved profiles", () => {
  const colors = Array(25).fill(0x123456);
  const data = { selected: 3, custom: [{ name: "Mine", colors }] };
  expect(decodeProfiles(JSON.stringify(data))).toEqual({ ...data, selected: 8 });
  for (let i = 0; i <= 8; i++) {
    expect(decodeProfiles(JSON.stringify({ ...data, selected:i, presetCount:8 })).selected).toBe(i);
  }
  for (const raw of [null, "{", JSON.stringify({ ...data, selected: 4 }), JSON.stringify({...data, custom: [{ name: "Mine", colors: [] }]})]) {
    expect(decodeProfiles(raw).selected).toBe(0);
  }
  colors[0] = 0x1000000;
  expect(decodeProfiles(JSON.stringify(data)).selected).toBe(0);
});
