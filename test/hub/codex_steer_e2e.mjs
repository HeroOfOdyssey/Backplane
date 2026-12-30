// Invoked by scripts/bench-codex-transport.py --hub-bin, never a live Hub.
// A real RPC retry uses the original message ID. The second message uses
// turn.start, a data/1 message, or the queue's "send now" action.
import assert from "node:assert/strict";
import {existsSync, mkdirSync, readFileSync, writeFileSync} from "node:fs";
import {networkInterfaces} from "node:os";
import {client, sleep, startHub, stopHub} from "../perf/lib.mjs";

const [bin, mode] = process.argv.slice(2);
const dir = process.cwd();
assert.deepEqual(Object.keys(networkInterfaces()), ["lo"]);
assert.equal(process.env.HOME, dir);
assert.equal(process.env.NO_SCOPE, "1");
const preference = ["effort", "speed", "sandbox"].includes(mode);
assert.ok((preference || ["direct", "queue", "phone", "image", "lost-ack", "busy-ack", "wrong-turn", "late-ack", "rejected", "unsupported", "error-after-send"].includes(mode)) && existsSync("fixture.json"));
// A solid 16x16 teal square generated for this test.
const picture={name:"teal.png", mime:"image/png",
  data:"iVBORw0KGgoAAAANSUhEUgAAABAAAAAQCAIAAACQkWg2AAAAGUlEQVR4nGOU3LeAgRTARJLqUQ2jGoaUBgCtRwGXS9mu8gAAAABJRU5ErkJggg=="};
let attachment;
const project = "p1700000000-1", thread = "t1700000001-2";
const home = dir + "/hub", log = home + "/events.jsonl", root = dir + "/project";
mkdirSync(home);
mkdirSync(root);
const second = "Second synthetic follow-up";
const seed = [
  {$:"ProjectCreated", id:project, title:"Temporary fixture", root, at:1700000000},
  {$:"ThreadCreated", id:thread, project, title:"Steering", env:"local", branch:"", worktree:"", provider:"codex", model:"", at:1700000001},
  {$:"ModesSet", id:thread, runtime:"approval-required", model:"", interaction:"", at:1700000002},
  {$:"SettingSet", key:"codex.transport", value:"app-server", at:1700000003},
];
if (mode==="effort") seed.push({$:"SettingSet", key:"effort."+thread, value:"high", at:1700000004});
if (mode === "queue") seed.push(
  {$:"SettingSet", key:"thread.config.hold."+thread, value:"on", at:1700000004},
  // Hub::turn_start persists the visible message and its queue record as a pair.
  {$:"MessagePosted", thread, msg:"m-selected", role:"user", text:second, at:1700000005},
  {$:"TurnQueued", thread, msg:"m-selected", text:second, at:1700000005},
);
writeFileSync(log, seed.map(e=>JSON.stringify(e)).join("\n")+"\n");
function events() {
  // The last append can still be in flight. Parse only complete records.
  return readFileSync(log, "utf8").split("\n").slice(seed.length,-1).map(line=>JSON.parse(line));
}
const count = test => events().filter(test).length;
const steer = e => e.$==="ActivityLogged" && ["steer","steer-request"].includes(e.kind);
const accepted = e => steer(e) && e.summary.includes("Codex accepted");
const warning = e => steer(e) && e.tone==="warn";
const unknown = e => warning(e) && e.summary.includes("delivery is unconfirmed");
const busy = e => warning(e) && e.summary.includes("awaiting confirmation");
const complete = e => e.$==="TurnChanged" && e.state==="completed";
const hub = await startHub({bin, home, port:40193, host:"127.0.0.1", standins:dir+"/bin", log:dir+"/hub.log"});
// Use a new mobile-protocol connection for every request. A retry after a
// reconnect cannot rely on a particular connection's local state.
async function mobile(method, params={}) {
  const ws = new WebSocket("ws://127.0.0.1:40193/ws?data=1&enc=json&token="+encodeURIComponent(hub.token));
  let timeout;
  try {
    return await new Promise((resolve, reject)=>{
      timeout=setTimeout(()=>reject(Error("mobile timeout "+method)), 5000);
      ws.onerror=()=>reject(Error("mobile socket "+method));
      ws.onclose=()=>reject(Error("mobile closed "+method));
      ws.onopen=()=>ws.send(JSON.stringify({id:1,m:method,p:{thread,...params}}));
      ws.onmessage=e=>{
        const msg=JSON.parse(e.data);
        if (msg.t==="reply" && msg.id===1) {
          if (msg.ok) resolve(msg.result);
          else reject(Error(method+" rejected"));
        }
      };
    });
  } finally { clearTimeout(timeout); ws.close(); }
}
let c;
// A log append is observable before the client projection has folded it.
// Reconnect only to read. Never retry the message or relax the final counts.
async function projected(ready) {
  const deadline = Date.now()+2000;
  for (;;) {
    const {entries}=await mobile("thread.entries");
    if (ready(entries)) return entries;
    assert.ok(Date.now()<deadline, "mobile history did not catch up with the saved activity");
    await sleep(25);
  }
}
try {
  c = await client(hub);
  async function rpc(method, params) {
    const result = await c.rpc(method, {thread, ...params}, 5000);
    assert.ok(result?.o?.ok, method);
  }
  async function until(test, step, timeout=10000) {
    const deadline = Date.now()+timeout;
    while (!test()) {
      assert.ok(Date.now()<deadline, step);
      await sleep(20);
    }
  }
  await rpc("turn.start", {text:"Synthetic opening", msg:"m-open"});
  await until(()=>existsSync("ready"), "first model request");
  async function follow(clientId, text) {
    if (mode==="direct" || mode==="queue") return rpc("turn.start", {text, msg:clientId});
    const attach=mode==="image"&&clientId==="m-follow";
    const {entry}=await mobile("message.send", {clientId, text, ...(attach?{attachments:[picture]}:{})});
    assert.equal(entry.clientId, clientId);
    assert.equal(entry.id, clientId);
    assert.equal(entry.text, text);
    if (attach) {
      assert.equal(entry.attachments.length,1);
      attachment??=entry.attachments[0].id;
      assert.equal(entry.attachments[0].id,attachment);
    }
  }
  async function setPreference(restore) {
    if (mode==="sandbox") {
      return rpc("setting.set", {key:"sandbox.project."+project+".profile", value:restore ? "" : "workspace"});
    }
    if (mode==="effort") return rpc("thread.effort", {effort:restore ? "high" : "low"});
    return rpc("thread.speed", {speed:restore ? "" : "fast"});
  }
  if (preference) await setPreference(false);
  for (let i=0; i<(preference?1:2); ++i) await follow("m-follow","First synthetic follow-up");
  const lost = mode==="lost-ack", uncertain = mode==="wrong-turn" || mode==="error-after-send", late = mode==="late-ack";
  const rejected = mode==="rejected", unsupported = mode==="unsupported";
  const overlap = mode==="busy-ack";
  const refused = rejected || preference;
  if (refused || unsupported) {
    const expected = preference ? "settings have changed" : rejected ? "rejected the follow-up" : "does not support";
    await until(()=>count(e=>warning(e) || accepted(e))>0, "first follow-up resolved");
    assert.equal(count(e=>warning(e) && e.summary.includes(expected)),1,"first follow-up refused");
    assert.equal(count(accepted), 0);
    assert.equal(count(complete), 0);
    const entries = await projected(rows=>rows.some(e=>e.tone==="warn" && e.text.includes(expected)));
    assert.equal(entries.filter(e=>e.tone==="warn" && e.text.includes(expected)).length,1);
    if (preference) {
      await setPreference(true);
      // A mobile reconnect must not accidentally send the saved refusal.
      await follow("m-follow","First synthetic follow-up");
    }
  } else if (lost || overlap || uncertain || late) {
    await until(()=>existsSync("acknowledged"), "server received the first follow-up");
    if (uncertain) {
      await until(()=>count(warning)===1, "warning after ambiguous reply");
      assert.equal(count(unknown),1,"ambiguous response must not imply the follow-up was rejected");
    }
    if (late) {
      await until(()=>count(unknown)===1, "steer deadline while upstream is silent", 21000);
      assert.equal(count(complete), 0);
      const entries=await projected(rows=>rows.some(e=>e.tone==="warn" && e.text.includes("delivery is unconfirmed")));
      assert.equal(entries.filter(e=>e.tone==="warn" && e.text.includes("delivery is unconfirmed")).length, 1);
    }
    assert.equal(count(accepted), 0);
  } else await until(()=>count(accepted)===1, "first acknowledgment");
  if (mode==="queue") await rpc("queue.steer", {msg:"m-selected"});
  else await follow("m-second",second);
  if (late) {
    await until(()=>existsSync("stale-reply"), "old reply delivered during new request");
    await sleep(200);
    assert.equal(count(accepted), 0, "old reply cannot acknowledge the new request");
    writeFileSync("allow-current-reply", "");
  }
  if (overlap) {
    await until(()=>count(busy)===1,"second message refused before first receipt");
    assert.equal(count(accepted),0);
    writeFileSync("release-first", "");
  }
  const confirmations = lost || unsupported ? 0 : uncertain || late || refused || overlap ? 1 : 2;
  if (lost) await until(()=>count(busy)===1, "blocked while awaiting acknowledgment");
  else if (unsupported) await until(()=>count(e=>warning(e) && e.summary.includes("does not support"))===2, "second message refused locally");
  else await until(()=>count(accepted)===confirmations, "second acknowledgment");
  writeFileSync("release", "");
  await until(()=>count(complete)>0, "completion");
  assert.equal(count(complete), 1);
  assert.equal(count(e=>e.$==="TurnChanged" && e.state==="running"), 1);
  assert.equal(count(e=>e.$==="MessagePosted" && e.msg==="m-follow"), 1);
  assert.equal(count(e=>e.msg==="m-follow:before"), 0);
  if (mode==="queue") {
    assert.equal(count(e=>e.$==="QueueTakenOne" && e.msg==="m-selected"), 1);
    assert.equal(count(e=>e.$==="MessagePosted" && e.msg==="m-selected"), 0, "must not post again on take");
  }
  else assert.equal(count(e=>e.$==="MessagePosted" && e.msg==="m-second"), 1);
  if (lost) await until(()=>count(unknown)===1, "unconfirmed at completion");
  assert.equal(count(accepted), confirmations);
  assert.equal(count(unknown), lost||uncertain||late?1:0);
  assert.equal(count(warning), lost||unsupported?2:uncertain||late||refused||overlap?1:0);
  const receipts=events().filter(steer);
  const entries=await projected(rows=>receipts.every(r=>rows.some(e=>e.kind==="note" && e.text===r.summary && e.tone===r.tone)));
  assert.ok(!JSON.stringify([events(),entries]).includes("Synthetic private detail"));
  const messages=entries.filter(e=>e.kind==="user");
  assert.deepEqual(messages.filter(e=>e.id==="m-follow").map(e=>e.text), ["First synthetic follow-up"]);
  if (mode==="image") {
    assert.deepEqual(messages.flatMap(e=>e.attachments||[]).map(a=>a.id), [attachment]);
    const image=await mobile("attachment.get", {id:attachment});
    assert.equal(image.mime,picture.mime);
    assert.equal(image.data,picture.data);
    assert.equal(image.bytes,82);
  }
  assert.deepEqual(messages.filter(e=>e.id===(mode==="queue"?"m-selected":"m-second")).map(e=>e.text), [second]);
  const notes=entries.filter(e=>e.kind==="note");
  // A reconnect must show exactly one request and the right result for
  // each post, even when a local refusal overtakes an earlier receipt.
  assert.equal(count(steer),4);
  assert.equal(count(e=>steer(e) && e.kind==="steer" && e.tone==="info"), confirmations);
  assert.equal(count(e=>steer(e) && e.kind==="steer-request"), 2);
  for(const n of [1,2]){
    const pair=events().filter(e=>steer(e)&&e.summary.startsWith("Follow-up "+n+" · "));
    assert.equal(pair.length,2,"missing or duplicated record for follow-up "+n);
    assert.match(pair[0].summary,/Delivery requested/);
    const confirmed=n===1 ? !(lost||uncertain||late||refused||unsupported) : !(lost||overlap||unsupported);
    assert.equal(accepted(pair[1]),confirmed);
    assert.equal(warning(pair[1]),!confirmed);
    assert.equal(unknown(pair[1]),n===1&&(lost||uncertain||late));
  }
  if (overlap) {
    const receipts=events().filter(e=>busy(e)||accepted(e)).map(e=>e.summary);
    assert.match(receipts[0],/^Follow-up 2 /,JSON.stringify(receipts));
    assert.match(receipts[1],/^Follow-up 1 /,JSON.stringify(receipts));
  }
  const visible=e=>notes.filter(n=>n.text===e.summary && n.tone===e.tone).length;
  for (const event of events().filter(steer)) {
    assert.equal(visible(event), count(e=>steer(e) && e.summary===event.summary && e.tone===event.tone), event.summary);
  }
} finally {
  c?.ws.close();
  stopHub(hub);
  if (hub.proc.exitCode===null && hub.proc.signalCode===null) {
    await new Promise(resolve=>hub.proc.once("exit", resolve));
  }
}
