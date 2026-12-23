// Synthetic hub exercising the normal web pane entry points in Chrome.
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { resolve } from "node:path";

const root = resolve(import.meta.dir, "../..");
const { chromium } = createRequire(resolve(root, "tools/browser/package.json"))("playwright-core");
const built = await Bun.build({
  entrypoints: [resolve(root, "web/src/viewers/viewer-pane.ts")],
  target: "browser",
  plugins: [{
    name: "test-locale",
    setup(build) {
      build.onResolve({ filter: /^virtual:i18n$/ }, () => ({ path: "locale", namespace: "fixture" }));
      build.onLoad({ filter: /.*/, namespace: "fixture" }, () => ({ contents: "export const CATALOGS={en:{}}" }));
    },
  }],
});
const js = await built.outputs[0].text();
const browser = await chromium.launch({ channel: "chrome", headless: true });
try {
  const page = await browser.newPage();
  const errors = [];
  const screens = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.route("**/*", r => {
    const url = new URL(r.request().url());
    if (url.pathname === "/viewer.js") return r.fulfill({ contentType: "text/javascript", body: js });
    if (url.pathname.endsWith(".jpg")) {
      const conditional = r.request().headers()["if-none-match"];
      screens.push({ search: Object.fromEntries(url.searchParams), conditional });
      const headers = { ETag: '"fixture"', "X-Backplane-Frame-Id": "fixture" };
      if (conditional) return r.fulfill({ status: 304, headers });
      return r.fulfill({
        contentType: "image/svg+xml", headers,
        body: '<svg xmlns="http://www.w3.org/2000/svg" width="300" height="480"/>',
      });
    }
    return r.fulfill({ contentType: "text/html", body: '<div id="pane" class="bp-viewer-pane" style="width:900px;height:530px"></div>' });
  });
  await page.goto("http://127.0.0.1:39929/");
  await page.addStyleTag({ path: resolve(root, "web/dist/assets/style.css") });
  await page.evaluate(async () => {
    const { mountViewerPane } = await import("/viewer.js");
    window.calls = [];
    const hub = {
      hello: { epoch: "fixture" },
      hasFeature: feature => feature === "editorStream",
      onBinary: () => () => {},
      onFrame: () => () => {},
      async rpc(method, args) {
        window.calls.push({ method, ...args });
        if (method === "viewer.files") return { root: "/example", pcb: "/example/board.kicad_pcb", sexcrandr: true };
        if (method === "mech.list") return { parts: ["bracket.step"], primary: "bracket.step" };
        if (method === "sexcrandr.pane") {
          if (args.action === "status") return { phase: window.noRenderer ? "unavailable" : "ready", shots: ["hero"] };
          if (args.action === "start") return new Promise(resolve => {
            window.finishStart = () => resolve({ job: "late", phase: "prepare" });
          });
          if (args.action === "poll") return { phase: "unavailable" };
          return { phase: "cancelled" };
        }
        if (method === "editor.stream.video") throw new Error("video route unavailable for fixture");
        if (method === "editor.stream.caps") return { available: true };
        if (method === "editor.stream.start") return { session: "fixture" };
        return {};
      },
    };
    window.hide = hidden => {
      Object.defineProperty(document, "hidden", { configurable: true, value: hidden });
      document.dispatchEvent(new Event("visibilitychange"));
    };
    window.viewer = mountViewerPane(document.getElementById("pane"), { hub, closeViewer() {} });
    window.viewer.open("browser", "fixture");
  });
  await page.getByTestId("browser-frame").waitFor();
  await page.waitForFunction(() => window.calls.some(c => c.method === "editor.stream.video" && c.op === "offer"));
  await page.getByTestId("browser-more").click();
  await page.getByRole("combobox", { name: "Stream quality" }).selectOption("data_saver");
  await page.waitForTimeout(800);
  assert(screens.some(r => r.search.max_width === "960" && r.conditional === '"fixture"'));
  await page.evaluate(() => window.hide(true));
  const count = screens.length;
  await page.waitForTimeout(820);
  assert.equal(screens.length, count, "hidden Browser does not request snapshots");
  await page.evaluate(() => { window.hide(false); window.viewer.open("board", "fixture"); });
  await page.getByRole("button", { name: "KiCad ▾" }).click();
  await page.locator(".bp-editor-stream").waitFor();
  await page.waitForFunction(() => window.calls.some(c => c.method === "editor.stream.frame" && c.session === "fixture"));
  await page.evaluate(() => window.viewer.close());
  await page.waitForFunction(() => window.calls.some(c => c.method === "editor.stream.stop" && c.session === "fixture"));
  // A late Studio reply must not tear down a deliberately selected stream.
  await page.evaluate(() => window.viewer.open("3d", "fixture"));
  await page.waitForFunction(() => !!window.finishStart);
  const toggle = page.getByRole("button", { name: "KiCad ▾" });
  await toggle.click();
  await page.evaluate(() => window.finishStart());
  await page.waitForFunction(() => window.calls.some(c => c.action === "cancel" && c.job === "late"), null, { timeout: 3000 });
  assert(await page.locator(".bp-editor-stream").isVisible());
  await page.evaluate(() => { window.noRenderer = true; window.calls.length = 0; });
  await toggle.click();
  await page.waitForFunction(() => window.calls.some(c => c.method === "viewer.watch" && c.kind === "3d"));
  assert(await page.evaluate(() => window.calls.some(c => c.method === "sexcrandr.pane" && c.action === "status")));
  // An available PCB renderer must not claim an unrelated STEP model.
  await page.evaluate(() => {
    window.noRenderer = false;
    window.calls.length = 0;
    window.viewer.open("mech", "fixture", { path: "bracket.step" });
  });
  await page.waitForFunction(() => window.calls.some(c =>
    c.method === "viewer.watch" && c.kind === "3d" && c.path === "bracket.step"));
  assert(!await page.evaluate(() => window.calls.some(c => c.method === "sexcrandr.pane")));
  await page.evaluate(() => window.viewer.close());
  assert.deepEqual(errors, []);
  console.log("PASS stream options, video offer and JPEG fallback, hidden pause, editor lifecycle, Studio precedence, mesh fallback and STEP selection");
} finally {
  await browser.close();
}
