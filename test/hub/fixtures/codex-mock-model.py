#!/usr/bin/python3 -IB
"""Executable stand-in for the Hub test. Only the isolated transport is real."""
import json
import os
from pathlib import Path
import socket
import subprocess
import sys
import threading
import time

directory = Path(__file__).resolve().parents[1]
if [name for _, name in socket.if_nameindex()] != ["lo"] or not (directory / "fixture.json").is_file():
    sys.exit("Run through bench-codex-transport.py in a private network namespace")
fixture = json.loads((directory / "fixture.json").read_text())
managed = fixture["mode"] in ("restart", "recall", "recall-steer", "warm", "cold", "warm-expire", "warm-steer", "exec")
if managed and sys.argv[1:3] == ["-c", 'cli_auth_credentials_store="file"']:
    del sys.argv[1:3]
    if sys.argv[1:3] == ["-c", 'model_provider="openai"']:
        del sys.argv[1:3]  # Only the private loopback fixture may receive a request.
if managed and sys.argv[1:] == [
        "-c", "features.daemon_auto_start=false", "-c", "analytics.enabled=false",
        "app-server", "--listen", "stdio://"]:
    # The profile inventory probe is separate from the actual model process.
    for line in sys.stdin:
        rpc = json.loads(line)
        if "id" not in rpc:
            continue
        result = {"initialize": {"userAgent": "codex/0.180.0"},
                  "account/read": {"account": {"type": "chatgpt", "email": "fixture@example.invalid"},
                                   "workspaceRouting": {"chatgptAccountId": "fixture"}},
                  "account/rateLimits/read": {}, "model/list": {"data": []}}[rpc["method"]]
        print(json.dumps(dict(id=rpc["id"], result=result)), flush=True)
    sys.exit(0)
if sys.argv[1:] == ["login", "status"]:
    print("API key configured", file=sys.stderr)
    sys.exit(0)
if fixture["mode"] == "exec" and sys.argv[1:3] == ["exec", "-p"]:
    profile = sys.argv[3]
    assert profile.startswith("bp-") and Path(profile).name == profile
    name = profile + ".config.toml"
    store = directory / "hub/providers/accounts-v1/11111111-1111-4111-8111-111111111111"
    assert (store / name).is_file() and not (store / name).is_symlink()
    (directory / "model" / name).write_bytes((store / name).read_bytes())
    (directory / "last-pid").write_text(str(os.getpid()))
elif sys.argv[1:] == ["app-server", "--listen", "stdio://"]:
    if managed:
        (directory / "last-pid").write_text(str(os.getpid()))
    with (directory / "launches").open("a") as launches:
        print("app-server", file=launches)
elif sys.argv[1:] != ["--version"]:
    sys.exit("Unexpected CLI invocation")
# No Hub environment, credentials or user home in the transport.
exe = fixture["codex"]
fault = fixture.get("mode")
if fault in ("rejected", "unsupported", "interrupt") and sys.argv[1] == "app-server":
    # In these cases the first follow-up must never reach the model. Ask
    # the real CLI to reject a stale turn, or stand in for a CLI without
    # turn/steer. Record attempts, including any accidental retry.
    def forward_input(server):
        attempts = 0
        try:
            for line in sys.stdin.buffer:
                msg = json.loads(line)
                if fault == "interrupt":
                    with (directory / "methods").open("a") as methods:
                        print(msg.get("method", "unexpected"), file=methods)
                if msg.get("method") == "turn/steer":
                    attempts += 1
                    with (directory / "attempts").open("a") as received:
                        print(msg["id"], file=received)
                    if attempts == 1:
                        if fault == "unsupported":
                            error = {"code": -32601, "message": "Synthetic method missing"}
                            send((json.dumps({"id": msg["id"], "error": error}) + "\n").encode())
                            continue
                        msg["params"]["expectedTurnId"] = "00000000-0000-4000-8000-000000000000"
                        line = (json.dumps(msg) + "\n").encode()
                server.stdin.write(line)
                server.stdin.flush()
        finally:
            server.stdin.close()

    output = threading.Lock()

    def send(line):
        with output:
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()

    with subprocess.Popen([exe, *sys.argv[1:]], env=fixture["env"], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as server:
        threading.Thread(target=forward_input, args=(server,), daemon=True).start()
        for line in server.stdout:
            if fault == "rejected":
                msg = json.loads(line)
                if str(msg.get("id", "")).startswith("steer-") and "error" in msg:
                    (directory / "rejection-code").write_text(str(msg["error"]["code"]))
            send(line)
    sys.exit(server.returncode)
if fault in ("lost-ack", "busy-ack", "wrong-turn", "late-ack", "error-after-send") and sys.argv[1] == "app-server":
    # The actual server processes turn/steer. Perturb only the first reply
    # on its return trip. Never inspect or change the Hub's input stream.
    changed = False
    held = None
    with subprocess.Popen([exe, *sys.argv[1:]], env=fixture["env"], stdout=subprocess.PIPE) as server:
        for line in server.stdout:
            msg = json.loads(line)
            steer = str(msg.get("id", "")).startswith("steer-") and "method" not in msg
            if not changed and steer:
                if not msg.get("result", {}).get("turnId"):
                    raise RuntimeError("Expected a successful fixture steer")
                changed = True
                (directory / "acknowledged").touch()
                if fault == "lost-ack":
                    continue
                if fault == "busy-ack":
                    # Release the original receipt only after the Hub has
                    # committed a warning about the second message.
                    deadline = time.monotonic() + 10
                    while not (directory / "release-first").exists():
                        if time.monotonic() > deadline:
                            raise TimeoutError("First receipt was not released")
                        time.sleep(.01)
                    sys.stdout.buffer.write(line)
                    sys.stdout.buffer.flush()
                    continue
                if fault == "late-ack":
                    held = line
                    continue
                if fault == "error-after-send":
                    msg = {"id": msg["id"], "error": {"code": -32603, "message": "Synthetic private detail"}}
                else:
                    msg["result"]["turnId"] = "different-synthetic-turn"
                line = (json.dumps(msg) + "\n").encode()
            elif held and steer:
                # Deliver the old reply only after a new request is in flight.
                # Hold the new reply to prove the two are never confused.
                sys.stdout.buffer.write(held)
                sys.stdout.buffer.flush()
                held = None
                (directory / "stale-reply").touch()
                deadline = time.monotonic() + 5
                while not (directory / "allow-current-reply").exists():
                    if time.monotonic() > deadline:
                        raise TimeoutError("Fixture did not release the current reply")
                    time.sleep(.01)
            sys.stdout.buffer.write(line)
            sys.stdout.buffer.flush()
    sys.exit(server.returncode)
os.execve(exe, [exe, *sys.argv[1:]], fixture["env"])
