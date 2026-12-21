import { expect, test } from "bun:test";
import { decodePlotChunk } from "../src/viewers/cbor";
import { aeChunkColor } from "../src/viewers/ae-theme";

test("authored strokes keep their width, color and opacity in either appearance", () => {
  const wire = { l: 14, m: 1, w: 200, c: 0x41c5ae, a: 128 };
  const c = decodePlotChunk({ ...wire, own: 1 });
  expect(c.own).toBe(true);
  expect(decodePlotChunk(wire).own).toBe(false);
  expect(decodePlotChunk({ ...wire, m: 0 }).own).toBe(true);
  for (const light of [false, true]) {
    expect(aeChunkColor(light, "1|sheet", c.layer, c.color, c.alpha, c.own)).toEqual([wire.c, 128 / 255]);
  }
});
