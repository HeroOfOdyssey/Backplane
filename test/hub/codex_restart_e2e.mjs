// Disposable home and private network supplied by bench-codex-transport.py.
import assert from "node:assert/strict";
import {existsSync, mkdirSync, readFileSync, writeFileSync} from "node:fs";
import {networkInterfaces} from "node:os";
import {client, startHub, stopHub} from "../perf/lib.mjs";

const [bin, mode] = process.argv.slice(2);
const dir = process.cwd();
assert.deepEqual(Object.keys(networkInterfaces()), ["lo"]);
assert.equal(process.env.HOME, dir);
assert.ok(process.env.NO_SCOPE === "1" && existsSync("fixture.json"));
const project = "p1700000000-1", thread = "t1700000001-2";
const home = dir + "/hub", log = home + "/events.jsonl", root = dir + "/project";
const id = "11111111-1111-4111-8111-111111111111";
const registry = home + "/providers/accounts-v1";
mkdirSync(registry+"/"+id, {recursive:true, mode:0o700});
mkdirSync(root);
writeFileSync(registry+"/profiles.json", JSON.stringify({version:1,
  profiles:[{id, provider:"codex", label:"Fixture", epoch:1}]}), {mode:0o600});
const settings = {"codex.transport":"app-server", ["account.thread."+thread+".codex"]:JSON.stringify({id,epoch:1})};
const recall = mode==="recall" || mode==="recall-steer";
if (mode==="exec") settings["codex.transport"]="cli";
if (recall) Object.assign(settings, {"recall.bots":"on", ["recall.thread."+thread]:"on"});
if (mode==="recall-steer") settings["effort."+thread]="high";
const seed = [
  {$:"ProjectCreated", id:project, title:"Temporary fixture", root, at:1700000000},
  {$:"ThreadCreated", id:thread, project, title:"Restart", env:"local", branch:"", worktree:"", provider:"codex", model:"", at:1700000001},
  {$:"ModesSet", id:thread, runtime:"approval-required", model:"", interaction:"", at:1700000002},
  ...Object.entries(settings).map(([key,value])=>({$:"SettingSet",key,value,at:1700000003})),
];
writeFileSync(log,seed.map(e=>JSON.stringify(e)).join("\n")+"\n",{flag:"wx"});
const history = ()=>readFileSync(log,"utf8").split("\n").slice(seed.length,-1).map(line=>JSON.parse(line));
async function lifecycle() {
  const hub = await startHub({bin,home,port:40193,host:"127.0.0.1",standins:dir+"/bin",log:dir+"/hub.log"});
  let c;
  const times=[], pids=[], rss=[];
  try {
    c = await client(hub);
    for (let i=0;i<5;i++) {
      if (i===4 && mode!=="exec") {
        mkdirSync(home+"/bots",{recursive:true});
        writeFileSync(home+"/bots/approval_grants.jsonl",JSON.stringify({
          id:"fixture-only",thread,project,tool:"fixture_dummy",scope:"this_project",created_at_ms:Date.now(),
        })+"\n",{flag:"ax",mode:0o600});
      }
      const steer=mode==="warm-steer" && i===1;
      if (steer) {
        writeFileSync("pause","");
        assert.ok(await c.until(2000,()=>existsSync("paused")));
      }
      const begin=performance.now();
      assert.ok((await c.rpc("turn.start",{thread,text:"fixture-warm-"+i,msg:"m-warm-"+i}))?.o.ok);
      if (steer) {
        assert.ok(await c.until(7000,()=>existsSync("steer-ready")));
        assert.ok((await c.rpc("turn.start",{thread,text:"fixture-steer-on-warm",msg:"m-steer"}))?.o.ok);
        assert.ok(await c.until(3000,()=>history().some(e=>e.kind==="steer" && e.summary.includes("Codex accepted"))));
        writeFileSync("release","");
      }
      const terminal=await c.until(9000,()=>c.seen.filter(e=>e.$==="TurnChanged" && e.thread===thread && e.state!=="running")[i]);
      times.push(Math.round(performance.now()-begin));
      if (terminal?.state!=="completed") console.error({i,times,pids},history().slice(-12).map(e=>[e.$,e.state,e.kind,e.summary]));
      assert.equal(terminal?.state,"completed");
      const pid=Number(readFileSync("last-pid","utf8"));
      pids.push(pid);
      if (mode!=="cold" && mode!=="exec" && !steer) {
        const status=readFileSync("/proc/"+pid+"/status","utf8");
        rss.push(Number(status.match(/VmRSS:\s+(\d+)/)?.[1]));
      }
      if (i===1 && mode==="warm-expire") {
        assert.ok(await c.until(36000,()=>!existsSync("/proc/"+pid)));
      }
    }
    console.log(JSON.stringify({mode,times,pids,rss}));
    const pattern=pids.map(p=>pids.indexOf(p));
    assert.deepEqual(pattern,["cold","exec"].includes(mode) ? [0,1,2,3,4] : mode==="warm" ? [0,0,0,0,4] : [0,0,2,2,4]);
    assert.equal(history().filter(e=>e.$==="SessionSet").length,mode==="exec" ? 1 : 2);
  } finally {
    c?.ws.close();
    stopHub(hub);
    if (hub.proc.exitCode===null && hub.proc.signalCode===null) await new Promise(r=>hub.proc.once("exit",r));
  }
}
if (["warm","cold","warm-expire","warm-steer","exec"].includes(mode)) {
  await lifecycle();
  process.exit(0);
}
for (const [i,text] of ["fixture-a-7931","fixture-b-2072","fixture-c-8125"].entries()) {
  const hub = await startHub({bin,home,port:40193,host:"127.0.0.1",standins:dir+"/bin",log:dir+"/hub.log"});
  let c;
  try {
    c = await client(hub);
    if (mode==="interrupt") {
      assert.ok((await c.rpc("turn.start",{thread,text,msg:"m-open"}))?.o.ok);
      assert.ok(await c.until(8000,()=>existsSync("ready")));
      assert.ok((await c.rpc("turn.interrupt",{thread}))?.o.ok);
      assert.ok(await c.until(3000,()=>readFileSync("methods","utf8").includes("turn/interrupt")));
      assert.deepEqual(readFileSync("methods","utf8").trim().split("\n"),
        ["initialize","initialized","thread/start","turn/start","turn/interrupt"]);
      writeFileSync("release","");
      assert.ok(history().some(e=>e.$==="TurnChanged" && e.state==="interrupted"));
      break;
    }
    if (i===2) {
      mkdirSync(home+"/bots",{recursive:true});
      writeFileSync(home+"/bots/approval_grants.jsonl",JSON.stringify({
        id:"fixture-only",thread,project,tool:"fixture_dummy",scope:"this_project",created_at_ms:Date.now(),
      })+"\n",{flag:"ax",mode:0o600});
    }
    assert.ok((await c.rpc("turn.start",{thread,text,msg:"m-turn-"+i}))?.o.ok);
    if (mode==="recall-steer" && i===0) {
      assert.ok(await c.until(8000,()=>existsSync("ready")));
      assert.ok((await c.rpc("turn.start",{thread,text:"fixture-follow-2397",msg:"m-follow"}))?.o.ok);
      assert.ok(await c.until(3000,()=>history().some(e=>e.kind==="steer" && e.summary.includes("Codex accepted"))));
      assert.ok((await c.rpc("thread.effort",{thread,effort:"low"}))?.o.ok);
      assert.ok((await c.rpc("turn.start",{thread,text:"fixture-refused-5839",msg:"m-declined"}))?.o.ok);
      assert.ok(await c.until(3000,()=>history().some(e=>e.kind==="steer" && e.tone==="warn" && e.summary.includes("settings have changed"))));
      assert.ok((await c.rpc("thread.effort",{thread,effort:"high"}))?.o.ok);
      writeFileSync("release","");
    }
    const terminal = await c.until(9000,()=>history().filter(e=>e.$==="TurnChanged" && e.state!=="running")[i]);
    if (terminal?.state!=="completed") console.error(history().slice(-10).map(e=>[e.$,e.state,e.kind,e.summary]));
    assert.equal(terminal?.state,"completed");
    const sessions = history().filter(e=>e.$==="SessionSet").map(e=>e.session);
    assert.equal(new Set(sessions).size, recall ? i+1 : (i===2 ? 2 : 1));
    assert.equal(history().filter(e=>e.kind==="account-start").length, i===2 ? 1 : 0);
  } finally {
    c?.ws.close();
    stopHub(hub);
    if (hub.proc.exitCode===null && hub.proc.signalCode===null) await new Promise(r=>hub.proc.once("exit",r));
  }
}
