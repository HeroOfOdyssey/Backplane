"""Linux offline benchmark of both compiled Backplane Codex drivers.

Run with Python 3.12, websockets.sync and the Rust host test executable.
No model account or running Backplane process is used. Fails closed without
a private network namespace. All provider subprocesses get a fresh HOME.
"""
import argparse
import base64
import ctypes
import json
import math
import resource
import shutil
import signal
import socket
import statistics
import subprocess
import tempfile
import threading
import time
from contextlib import contextmanager
from http import HTTPStatus
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from uuid import uuid4

from websockets.exceptions import ConnectionClosed
from websockets.sync.server import serve

arrivals = []
MODEL = "gpt-6.2-sol"
WIRE = {"normal": None, "fast": "priority", "ultrafast": "ultrafast"}
CATALOG = json.dumps({"models": [{
    "slug": MODEL, "display_name": "Synthetic", "description": "Fixture",
    "default_reasoning_level": "high",
    "supported_reasoning_levels": [{"effort": "high", "description": "high"}],
    "shell_type": "shell_command", "visibility": "list", "supported_in_api": True,
    "priority": 1, "base_instructions": "Synthetic.", "supports_reasoning_summaries": False,
    "support_verbosity": False, "truncation_policy": {"mode": "tokens", "limit": 10000},
    "supports_parallel_tool_calls": False, "context_window": 100000,
    "experimental_supported_tools": [], "additional_speed_tiers": ["fast", "ultrafast"],
    "service_tiers": [{"id": key, "name": key, "description": key}
                      for key in ("priority", "ultrafast")],
}]})
requests = []
first_request = threading.Event()
release_reply = threading.Event()
release_reply.set()
stop_requested = threading.Event()


def offline():
    if not __debug__:
        raise RuntimeError("Assertions must be enabled")
    if ctypes.CDLL(None, use_errno=True).unshare(0x40000000):  # CLONE_NEWNET
        raise OSError(ctypes.get_errno(), "Private network namespace required")
    assert [name for _, name in socket.if_nameindex()] == ["lo"]
    subprocess.run(["/usr/sbin/ip", "link", "set", "lo", "up"], check=True)


def route(ws, request):
    path = request.path.split("?")[0]
    if path == "/v1/models":
        return ws.respond(HTTPStatus.OK, CATALOG)
    if path != "/v1/responses":
        return ws.respond(HTTPStatus.NOT_FOUND, "")


def respond(ws):
    while True:
        try:
            frame = ws.recv()
        except ConnectionClosed:
            return
        req = json.loads(frame)
        resp = dict(id="resp_" + uuid4().hex, object="response", status="in_progress",
                    model=req.get("model"), output=[])
        if req.get("generate", True):
            arrivals.append(time.perf_counter_ns())
        ws.send(json.dumps(dict(type="response.created", response=resp)))
        if req.get("generate", True):
            requests.append(req)
            first_request.set()
            # The late-ACK Hub case must cross the real 15s steering timeout
            # while keeping its original model request alive.
            if not release_reply.wait(27):
                raise TimeoutError("No steer acknowledgement before the mock deadline")
            if stop_requested.is_set():
                return
            item = dict(type="message", id="msg_" + uuid4().hex, role="assistant",
                        content=[dict(type="output_text", text="mock reply", annotations=[])],
                        status="completed")
            ws.send(json.dumps(dict(type="response.output_item.done", item=item, output_index=0)))
            resp["output"] = [item]
        resp.update(status="completed", usage=dict(input_tokens=3, output_tokens=2, total_tokens=5))
        ws.send(json.dumps(dict(type="response.completed", response=resp)))


def setup(d, port):
    Path(d, "tmp").mkdir()
    Path(d, "config.toml").write_text(f'''check_for_update_on_startup = false
model_provider = "fixture"
[features]
plugins = false
apps = false
[analytics]
enabled = false
[model_providers.fixture]
name = "fixture"
wire_api = "responses"
base_url = "http://127.0.0.1:{port}/v1"
model_catalog_url = "http://127.0.0.1:{port}/v1/models"
env_key = "MOCK_KEY"
supports_websockets = true
''')
    return dict(PATH="/usr/bin:/bin", HOME=d, CODEX_HOME=d, TMPDIR=d + "/tmp",
                MOCK_KEY="synthetic", RUST_LOG="warn")



class MCP(BaseHTTPRequestHandler):
    """Require a synthetic bearer. Only list tools, never run them."""
    def log_message(self, *args):
        pass

    def do_GET(self):
        self.send_error(405)

    def do_POST(self):
        if self.path != "/mcp" or self.headers.get("Authorization") != "Bearer fixture-only":
            self.send_error(403)
            return
        req = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if "id" not in req:
            self.send_response(202)
            self.end_headers()
            return
        if req["method"] == "initialize":
            result = dict(protocolVersion=req["params"]["protocolVersion"],
                          capabilities=dict(tools={}), serverInfo=dict(name="mock", version="1"))
        elif req["method"] == "tools/list":
            self.server.listed += 1
            catalogue = []
            if getattr(self.server, "grant", False):
                catalogue.append(dict(name="fixture_inspect", description="Inspect the synthetic fixture",
                                      inputSchema=dict(type="object", properties={}),
                                      annotations=dict(readOnlyHint=True)))
            result = dict(tools=catalogue)
        else:
            self.send_error(400)
            return
        data = json.dumps(dict(jsonrpc="2.0", id=req["id"], result=result)).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


@contextmanager
def child(args, d, env):
    proc = subprocess.Popen(args, env=env, cwd=d, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, text=True)
    try:
        yield proc
    finally:
        if not proc.stdin.closed:
            proc.stdin.close()
        try:
            proc.wait(timeout=4)
        except subprocess.TimeoutExpired:
            proc.kill()
            proc.wait()
            raise
        finally:
            proc.stdout.close()
            proc.stderr.close()


def send(proc, obj):
    print(json.dumps(obj), file=proc.stdin, flush=True)


def receive(proc):
    for line in proc.stdout:
        if line.startswith("BP:"):
            return json.loads(line[3:])
    raise RuntimeError(proc.stderr.read()[-800:] or "Missing benchmark pipe")


def reuse_probe(p, sid):
    """Direct RPC estimate with fixed tools and credentials. No Backplane reuse."""
    rows = []
    for seq in range(10, 13):
        requests.clear()
        arrivals.clear()
        start = time.perf_counter_ns()
        send(p, dict(id=seq, method="turn/start", params=dict(threadId=sid,
                     input=[dict(type="text", text="Synthetic message")],
                     effort="high", serviceTierForTurn="default")))
        tid = text = None
        for line in p.stdout:
            event = json.loads(line)
            if event.get("id") == seq:
                tid = event["result"]["turn"]["id"]
            params = event.get("params", {})
            if params.get("threadId") != sid:
                continue
            if event.get("method") == "item/completed" and params["item"]["type"] == "agentMessage":
                text = params["item"]["text"]
            if event.get("method") == "turn/completed" and tid and params["turn"]["id"] == tid:
                finished = time.perf_counter_ns()
                assert params["turn"]["status"] == "completed" and text == "mock reply"
                break
        else:
            raise RuntimeError("EOF during reuse probe")
        req, = requests
        assert "service_tier" not in req and req["reasoning"]["effort"] == "high"
        rows.append(dict(mode="direct-warm-probe", phase="resume", speed="normal",
                         tier="omitted", dispatch_ms=round((arrivals[0]-start)/1e6, 3),
                         complete_ms=round((finished-start)/1e6, 3)))
    return rows


def run_turn(args, bridge, d, env, tools, mode, sid, speed, *, changes=None, reset=False):
    requests.clear()
    arrivals.clear()
    before = tools.listed
    start = time.perf_counter_ns()
    probe = mode == "direct-warm-probe"
    changes = changes or {}
    send(bridge, dict(mode="app-server" if probe else mode, session=sid, port=tools.server_port,
                      speed="" if speed == "normal" else speed, **changes))
    launch = receive(bridge)
    assert launch["reset"] == reset, (changes, launch["reset"])
    assert launch["args"][0] == ("exec" if mode == "cli" else "app-server")
    extra = dict(launch["env"])
    assert extra == {"BACKPLANE_MCP_BEARER_TOKEN": "fixture-only"}
    actual = message = finished = None
    with child([args.codex, *launch["args"]], d, env | extra) as p:
        for line in launch["send"]:
            print(line, file=p.stdin, flush=True)
        if launch["close"]:
            p.stdin.close()
        for line in p.stdout:
            send(bridge, json.loads(line))
            response = receive(bridge)
            for outgoing in response["send"]:
                print(outgoing, file=p.stdin, flush=True)
            for shape in response["shapes"]:
                kind = shape["type"]
                if kind == "thread.started":
                    actual = shape["thread_id"]
                elif kind == "item.completed" and shape["item"]["type"] == "agent_message":
                    message = shape["item"]["text"]
                elif kind == "turn.completed":
                    finished = time.perf_counter_ns()
                    assert shape["usage"]["output_tokens"] > 0
                elif kind in ("turn.failed", "error", "bp.ask"):
                    raise RuntimeError(str(shape)[:500])
            if finished:
                break
        if not finished:
            raise RuntimeError(p.stderr.read()[-800:] or "Turn did not complete")
        if probe:
            assert tools.listed > before and actual
            rows = reuse_probe(p, actual)
    send(bridge, None)
    if probe:
        return actual, rows
    assert p.returncode == 0 and actual and (not sid or (actual != sid) == reset)
    assert message == "mock reply" and len(requests) == len(arrivals) == 1
    req = requests[0]
    assert req["model"] == MODEL and req["reasoning"]["effort"] == "high"
    payload = json.dumps(req)
    assert ("fixture_inspect" in payload) == getattr(tools, "grant", False), "wrong MCP tool set"
    if changes.get("instructions") == "second":
        assert "Replacement instructions" in payload and "Synthetic instructions" not in payload
    else:
        assert "Synthetic instructions" in payload
    if sid:
        assert ("mock reply" in payload) == (not reset), "wrong history on provider request"
        if changes.get("message") == "second":
            assert "Second synthetic message" in payload
            assert ("Synthetic message" in payload) == (not reset), "old user message leaked"
    assert tools.listed > before, "missing authenticated MCP handshake"
    return actual, dict(mode=mode, phase="resume" if sid else "fresh", speed=speed,
                        tier=req.get("service_tier", "omitted"),
                        dispatch_ms=round((arrivals[0]-start)/1e6, 3),
                        complete_ms=round((finished-start)/1e6, 3))


def scenario(args, port, tools, mode, speeds):
    with tempfile.TemporaryDirectory(dir=args.scratch) as d:
        env = setup(d, port)
        Path(d, ".offline-benchmark").touch()
        with child([args.test_bin, "codex_transport_bench_pipe", "--ignored", "--nocapture"],
                   d, env) as bridge:
            assert receive(bridge) == "ready"
            sid = ""
            results = []
            for speed in speeds:
                signal.alarm(20)
                selected = mode[len(results)] if isinstance(mode, list) else mode
                sid, row = run_turn(args, bridge, d, env, tools, selected, sid, speed)
                signal.alarm(0)
                if isinstance(row, list):
                    results.extend(row)
                else:
                    results.append(row)
            return results


def steering(args, port, tools):
    """Hold the first generation open until the actual server acknowledges the steer."""
    requests.clear()
    first_request.clear()
    release_reply.clear()
    signal.alarm(25)
    marker = "Second synthetic follow-up"
    with tempfile.TemporaryDirectory(dir=args.scratch) as d:
        env = setup(d, port)
        Path(d, ".offline-benchmark").touch()
        with child([args.test_bin, "codex_transport_bench_pipe", "--ignored", "--nocapture"],
                   d, env) as bridge:
            assert receive(bridge) == "ready"
            send(bridge, dict(mode="app-server", session="", port=tools.server_port, speed="fast"))
            launch = receive(bridge)
            methods, acks, turns = [], [], []
            with child([args.codex, *launch["args"]], d, env | dict(launch["env"])) as p:
                for line in launch["send"]:
                    print(line, file=p.stdin, flush=True)
                try:
                    for line in p.stdout:
                        event = json.loads(line)
                        send(bridge, event)
                        response = receive(bridge)
                        for outgoing in response["send"]:
                            methods.append(json.loads(outgoing).get("method"))
                            print(outgoing, file=p.stdin, flush=True)
                        if event.get("id") == 3 and "result" in event:
                            tid = event["result"]["turn"]["id"]
                            assert first_request.wait(6)
                            send(bridge, dict(benchSteer=marker))
                            steer, = receive(bridge)["send"]
                            rpc = json.loads(steer)
                            assert rpc["params"]["expectedTurnId"] == tid
                            methods.append(rpc["method"])
                            print(steer, file=p.stdin, flush=True)
                        for shape in response["shapes"]:
                            if shape["type"] == "bp.steer":
                                assert shape["ok"], shape
                                acks.append(event["result"]["turnId"])
                                release_reply.set()
                            if shape["type"] == "turn.failed":
                                raise RuntimeError(shape)
                            if shape["type"] == "turn.completed":
                                turns.append(event["params"]["turn"]["id"])
                        if turns:
                            break
                finally:
                    release_reply.set()
            send(bridge, None)
            assert p.returncode == 0 and acks == turns == [tid]
            assert methods.count("turn/start") == methods.count("turn/steer") == 1
            assert "turn/interrupt" not in methods and len(requests) == 2, (methods, len(requests))
            assert "Synthetic message" in json.dumps(requests[0]["input"])
            assert sum(json.dumps(r["input"]).count(marker) for r in requests) == 1
            assert marker in json.dumps(requests[1]["input"])
            print("PASS one process, one turn/start, one steer ACK, two model requests, follow-up once")
    signal.alarm(0)


def isolation(args, port, tools):
    """Two genuine driver turns per case. Only the synthetic launch inputs vary."""
    with ThreadingHTTPServer(("127.0.0.1", 0), MCP) as replacement:
        replacement.listed = 0
        threading.Thread(target=replacement.serve_forever, daemon=True).start()
        try:
            cases = [
                ("same context, speed changed", {}),
                ("account changed", {"account": "second"}),
                ("account signed in again", {"account": "renewed"}),
                ("unverified login", {"account": "unbound"}),
                ("MCP endpoint changed", {}),
                ("MCP grant removed", {"grant": "revoked"}),
                ("instructions changed", {"instructions": "second"}),
                ("workspace changed", {"workspace": "second"}),
                ("permissions changed", {"interaction": "second"}),
            ]
            for name, change in cases:
                with tempfile.TemporaryDirectory(dir=args.scratch) as d:
                    env = setup(d, port)
                    Path(d, ".offline-benchmark").touch()
                    with child([args.test_bin, "codex_transport_bench_pipe", "--ignored",
                                "--nocapture"], d, env) as bridge:
                        signal.alarm(30)
                        assert receive(bridge) == "ready"
                        tools.grant = name == "MCP grant removed"
                        sid, first = run_turn(args, bridge, d, env, tools, "app-server", "", "fast")
                        tools.grant = False
                        next_tools = replacement if name == "MCP endpoint changed" else tools
                        before = tools.listed
                        reset = bool(change) or next_tools is not tools
                        _, second = run_turn(args, bridge, d, env, next_tools, "app-server", sid,
                                             "normal", changes=dict(message="second", **change), reset=reset)
                        if next_tools is replacement:
                            assert tools.listed == before
                        assert first["tier"] == "priority" and second["tier"] == "omitted"
                        signal.alarm(0)
                        print("PASS", name, "fresh" if reset else "resumed", flush=True)
        finally:
            replacement.shutdown()


def summarize(rows):
    for mode in ("cli", "app-server", "direct-warm-probe"):
        for phase in ("fresh", "resume"):
            group = [r for r in rows if r["mode"] == mode and r["phase"] == phase]
            if not group:
                continue
            print(mode, phase, "n", len(group), end=" ")
            for metric in ("dispatch_ms", "complete_ms"):
                vals = sorted(r[metric] for r in group)
                print(metric, "median", round(statistics.median(vals), 2),
                      "p90", vals[math.ceil(len(vals)*0.9)-1], end=" ")
            print()


HUB_CASES = ("direct", "queue", "phone", "image", "lost-ack", "busy-ack", "wrong-turn", "late-ack",
             "rejected", "unsupported", "error-after-send", "effort", "speed", "sandbox",
             "restart", "recall", "recall-steer", "interrupt", "warm", "cold", "warm-steer", "warm-expire", "exec")


def hub_steering(args, port):
    """Include the compiled hub, its durable log, real client RPCs and Codex.

    The model and login are fixtures. A private network namespace is already
    active. Hold the first generation until both steers have been attempted.
    A process restart or a repeated prompt fails the run.
    """
    bun = shutil.which("bun")
    if not bun:
        raise RuntimeError("Bun is required for the Hub WebSocket client")
    test = Path(__file__).resolve().parents[1] / "test" / "hub"
    for mode in args.hub_case or HUB_CASES:
        stop_requested.clear()
        requests.clear()
        first_request.clear()
        release_reply.clear()
        with tempfile.TemporaryDirectory(dir=args.scratch) as d:
            path = Path(d)
            model = path / "model"
            model.mkdir()
            model_env = setup(str(model), port)
            (path / "fixture.json").write_text(json.dumps(dict(codex=str(args.codex), env=model_env, mode=mode)))
            (path / "bin").mkdir()
            launcher = path / "bin" / "codex"
            shutil.copyfile(test / "fixtures/codex-mock-model.py", launcher)
            launcher.chmod(0o700)
            env = dict(PATH="/usr/bin:/bin", HOME=d, TMPDIR=d, NO_SCOPE="1", BACKPLANE_NO_SCOPE="1",
                       BACKPLANE_VAULT_KEYRING="file")
            continuity = mode in ("restart", "recall", "recall-steer")
            lifecycle = mode in ("cold", "warm", "warm-steer", "warm-expire", "exec")
            if lifecycle:
                release_reply.set()
                if mode not in ("cold", "exec"):
                    env["BACKPLANE_CODEX_WARM"] = "1"
            if continuity and mode != "recall-steer":
                release_reply.set()
            script = "codex_restart_e2e.mjs" if continuity or lifecycle or mode == "interrupt" else "codex_steer_e2e.mjs"
            cmd = [bun, str(test / script), str(args.hub_bin), mode]
            usage = resource.getrusage(resource.RUSAGE_CHILDREN)
            with subprocess.Popen(cmd, cwd=d, env=env) as driver:
                try:
                    deadline = time.monotonic() + (55 if mode == "warm-expire" else 35)
                    while driver.poll() is None:
                        if time.monotonic() > deadline:
                            raise TimeoutError("Hub steering fixture exceeded its deadline")
                        if first_request.is_set() and not (path / "ready").exists():
                            (path / "ready").touch()
                        if mode == "warm-steer":
                            if (path / "pause").exists() and not (path / "paused").exists():
                                release_reply.clear()
                                (path / "paused").touch()
                            if len(requests) == 2:
                                (path / "steer-ready").touch()
                        if (path / "release").exists():
                            if mode == "interrupt":
                                stop_requested.set()
                            release_reply.set()
                        time.sleep(.02)
                    assert driver.returncode == 0, (mode, driver.returncode)
                finally:
                    if mode == "interrupt":
                        stop_requested.set()
                    release_reply.set()
                    if driver.poll() is None:
                        driver.kill()
                        driver.wait()
            if lifecycle:
                end_usage = resource.getrusage(resource.RUSAGE_CHILDREN)
                elapsed_cpu = (end_usage.ru_utime - usage.ru_utime) + (end_usage.ru_stime - usage.ru_stime)
                print("fixture CPU seconds", mode, round(elapsed_cpu, 3))
                payloads = [json.dumps(req["input"]) for req in requests]
                if mode == "exec":
                    assert len(payloads) == 5
                    assert all(f"fixture-warm-{i}" in row for i, row in enumerate(payloads))
                    print("PASS hub CLI baseline")
                    continue
                assert len(payloads) == (6 if mode == "warm-steer" else 5), (mode, len(payloads))
                for i in range(5):
                    assert f"fixture-warm-{i}" in payloads[i + int(mode == "warm-steer" and i > 1)]
                if mode == "warm-steer":
                    assert payloads[2].count("fixture-steer-on-warm") == 1
                assert all(f"fixture-warm-{i}" not in payloads[-1] for i in range(4))
                print("PASS hub", mode, "turns and permission boundary")
                continue
            if mode == "interrupt":
                assert len(requests) == 1
                print("PASS hub interrupt, one native stop with no foreign control messages")
                continue
            if continuity:
                assert (path / "launches").read_text().splitlines() == ["app-server"] * 3
                inputs = [json.dumps(r["input"]) for r in requests]
                if mode == "recall-steer":
                    assert len(inputs) == 4, (mode, len(inputs))
                    assert all("fixture-refused-5839" not in entry for entry in inputs)
                    assert [entry.count("fixture-follow-2397") for entry in inputs] == [0, 1, 0, 0]
                    inputs.pop(1)
                assert len(inputs) == 3, (mode, len(inputs))
                first, resumed, reset = inputs
                assert first.count("fixture-a-7931") == 1
                counts = [[request.count(marker) for marker in ("fixture-a-7931", "fixture-b-2072", "fixture-c-8125")] for request in (first, resumed, reset)]
                assert resumed.count("fixture-a-7931") == resumed.count("fixture-b-2072") == 1, counts
                assert "fixture-a-7931" not in reset and "fixture-b-2072" not in reset
                assert reset.count("fixture-c-8125") == 1
                print("PASS hub", mode, "history survived restart and was excluded after policy change")
                continue
            assert (path / "launches").read_text().splitlines() == ["app-server"]
            assert len(requests) == (1 if mode == "unsupported" else 2), (mode, len(requests))
            a = json.dumps(requests[0]["input"])
            first, second = "First synthetic follow-up", "Second synthetic follow-up"
            assert "Synthetic opening" in a and first not in a and second not in a, mode
            if mode in ("rejected", "unsupported"):
                attempts = (path / "attempts").read_text().splitlines()
                assert len(attempts) == len(set(attempts)) == len(requests), (mode, attempts)
            if mode == "unsupported":
                print("PASS hub unsupported one attempt, no follow-up reached the model")
                continue
            b = json.dumps(requests[1]["input"])
            refused = mode in ("rejected", "effort", "speed", "sandbox")
            assert b.count(first) == (0 if refused else 1), mode
            for i, req in enumerate(requests):
                pictures = [part for item in req["input"] for part in item.get("content", [])
                            if isinstance(part, dict) and part.get("type") == "input_image"]
                assert len(pictures) == int(i == 1 and mode == "image"), (mode, i, len(pictures))
                if pictures:
                    url = pictures[0]["image_url"]
                    assert url.startswith("data:image/png;base64,")
                    png = base64.b64decode(url.split(",", 1)[1], validate=True)
                    assert png.startswith(b"\x89PNG\r\n\x1a\n")
                    # inputs::driver_input deliberately keeps a trailing
                    # file reference for the model, but not in the UI text.
                    label = "[attachment: " + str(path / "hub" / "attachments") + "/"
                    assert b.count(label) == 1, ("attachment trailer", b.count(label))
                    assert a.count(label) == 0
            if refused:
                assert b.count(second) == 1
                if mode == "rejected":
                    code = (path / "rejection-code").read_text()
                    assert code in ("-32600", "-32602"), code
                print("PASS hub", mode, "only the next follow-up received")
            elif mode in ("lost-ack", "busy-ack"):
                assert second not in b
                print("PASS hub", mode, "one server and turn, first received once, second held out")
            else:
                assert b.count(second) == 1 and b.index(first) < b.index(second), mode
                print("PASS hub", mode, "one server and turn, both follow-ups once in order")


def timeout(*_):
    raise TimeoutError("synthetic turn exceeded deadline")


def main():
    parser = argparse.ArgumentParser()
    binaries = parser.add_mutually_exclusive_group(required=True)
    binaries.add_argument("--test-bin", type=Path)
    binaries.add_argument("--hub-bin", type=Path, help="test active steering through a disposable Hub")
    parser.add_argument("--hub-case", choices=HUB_CASES, action="append", help="select a Hub case, repeatable")
    parser.add_argument("--codex", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=8, choices=range(1, 51))
    parser.add_argument("--scratch", type=Path, required=True)
    parser.add_argument("--json", action="store_true")
    parser.add_argument("--isolation", action="store_true", help="run only two-turn isolation checks")
    parser.add_argument("--steer", action="store_true", help="steer a single active mock turn")
    parser.add_argument("--warm-probe", action="store_true", help="also time direct RPC reuse on fixed synthetic inputs")
    args = parser.parse_args()
    args.scratch = args.scratch.resolve(strict=True)
    if args.hub_case and not args.hub_bin:
        parser.error("--hub-case requires --hub-bin")
    if args.hub_bin:
        if args.steer or args.isolation or args.json or args.warm_probe:
            parser.error("--hub-bin runs its own steering matrix")
        args.hub_bin = args.hub_bin.absolute()
    else:
        args.test_bin = args.test_bin.absolute()
    args.codex = args.codex.absolute()
    offline()
    signal.signal(signal.SIGALRM, timeout)
    rows = []
    with serve(respond, "127.0.0.1", 0, process_request=route) as srv, \
            ThreadingHTTPServer(("127.0.0.1", 0), MCP) as tools:
        tools.listed = 0
        for server in (tools, srv):
            threading.Thread(target=server.serve_forever, daemon=True).start()
        port = srv.socket.getsockname()[1]
        try:
            with tempfile.TemporaryDirectory(dir=args.scratch) as d:
                print(subprocess.check_output([args.codex, "--version"], cwd=d,
                                              env=setup(d, port), text=True).strip())
            if args.hub_bin:
                hub_steering(args, port)
                return
            if args.steer:
                steering(args, port, tools)
                return
            if args.isolation:
                isolation(args, port, tools)
                return
            modes = ["cli", "app-server"]
            # Use matching Normal requests for timing. Speed correctness is a separate run.
            for i in range(args.rounds):
                for mode in modes:
                    samples = scenario(args, port, tools, mode, ["normal"] * 4)
                    assert all(s["tier"] == "omitted" for s in samples)
                    rows.extend(samples)
                if args.warm_probe:
                    rows.extend(scenario(args, port, tools, "direct-warm-probe", ["normal"]))
                modes.reverse()
                print("round", i + 1, flush=True)
            summarize(rows)
            if args.json:
                print(json.dumps(rows))
            for mode in modes:
                correct = 0
                for start in WIRE:
                    cases = [start] + [s for s in WIRE if s != start]
                    results = scenario(args, port, tools, mode, cases)
                    print(mode, [(r["speed"], r["tier"]) for r in results])
                    for r in results:
                        expected = WIRE[r["speed"]] or "omitted"
                        if mode == "app-server" or r["phase"] == "fresh":
                            assert r["tier"] == expected
                        if r["phase"] == "resume" and r["tier"] == expected:
                            correct += 1
                print(mode, "changed tier correctly", correct, "/ 6")
            mixed = scenario(args, port, tools, ["cli", "app-server", "cli"],
                             ["fast", "normal", "fast"])
            assert [r["tier"] for r in mixed] == ["priority", "omitted", "priority"]
            print("CLI -> app-server -> CLI preserved conversation and original tier")
        finally:
            tools.shutdown()


if __name__ == "__main__":
    main()
