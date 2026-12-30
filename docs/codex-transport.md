# Codex connections

Settings → Agents → Codex connection selects how this hub starts Codex conversations and bots. **CLI** is the default. **App server (beta)** starts with the next turn, including a turn in an existing conversation. Select CLI to switch back. An in-progress turn keeps its original connection. This switch has no effect on other providers, account probes or separate text-generation helpers.

Both modes use the hub's selected Codex executable, login, working directory, sandbox and process supervisor. App server requires Codex 0.180.x or a later compatible 0.x release. It communicates over private stdin and stdout. It opens no listening port. A failed launch is reported to the thread. The driver never automatically resubmits a prompt via a different transport.

## Turn lifecycle

- The actor snapshots `codex.transport` when creating the driver. A missing choice or `cli` uses the unchanged `codex exec --json` driver. The settings RPC also accepts `app-server` and an empty value to reset.
- The app-server driver starts `codex app-server --listen stdio://`, initializes v2 and checks the server version before sending a prompt. App server rejects CLI profiles. The driver converts Backplane's profile to structured configuration for `thread/start` or `thread/resume`. Bearer values remain in the child environment. Images are local-image inputs. An unexpected thread or a non-idle thread stops the launch.
- Each `turn/start` carries the effective model speed. Normal sends `serviceTierForTurn: "default"`, Fast sends `"priority"` and UltraFast sends `"ultrafast"`. Omission or null would inherit the saved tier. This driver never edits the transcript or sets a saved tier. If you return to CLI, that driver may again inherit the old tier.
- Only matching thread and turn events produce output. The driver translates streamed text, final messages, tool activity, plan updates, reasoning summaries, usage and completion into the same shapes as CLI. Supported command and file approvals use the existing Backplane approval flow. Unsupported server requests get an explicit error. Interrupt targets the active turn, with normal process cleanup as the backstop.
- Each turn has its own driver. The Hub starts a new child by default. The optional reuse experiment below retains an idle process for short text conversations.

## Steering a running turn

Immediate messages, explicit queue steering and immediate wakes can use `turn/steer` on an active app-server child. The ordinary queue, deferred rides and quiet room notes still wait. The actor keeps the running reply and any pending permission requests intact. CLI and other providers retain their existing paths.

Backplane saves the post and records a follow-up request before writing to stdin. It leaves this input out of the unread-message retry ledger. The actor checks the launch generation, stop counter, session, workspace, account binding, sandbox, MCP configuration and thread modes. The request supplies the active provider thread ID, the required `expectedTurnId` from `turn/start`, a unique client message ID and input. Only the matching JSON-RPC response with the same turn ID confirms acceptance. This is a receipt from Codex, not a guarantee of a model reply.

There is one outstanding steer per child. A second immediate message while waiting, a turn still opening, a changed scope or a failed stdin enqueue produces a visible warning. A rejection leaves the running turn intact. A missing or mismatched acknowledgment, disconnect, cancellation or turn end with a request outstanding leaves delivery unconfirmed. The actor checks the 15-second deadline on its regular tick. It never automatically retries a steer, folds it into a later turn or restarts the child to deliver it. If the Hub itself crashes after saving the request, the durable request can remain without a receipt.

The effort and speed selected at launch stay fixed for the running turn. If either preference changes, submit new input after that turn ends. Restoring the original settings permits new follow-ups. Retrying a saved message ID never resends it.

The launcher captures the project, root and sandbox policy in the same read that selects the OS sandbox. The actor compares this selection when registering the child, including when the policy produced no wrapper. A mismatch during startup disables steering for that child. A later policy change blocks new input until the original settings are restored or the next turn starts.

Follow-ups are numbered within each running turn. The request and its eventual result use the same number even if a later message is declined first. A saved post that never reached the child cannot claim that child's next receipt. The check also compares the project root, agent and effective login selected for launch with the binding and fallback observed after account checks. If the selection changed while the child was being prepared, the original turn continues and steering is unavailable for that launch.

Only a well-formed rejection of the request or its parameters counts as a refusal. A missing method disables steering for that child. An internal error can arrive after acceptance. In that case Backplane reports delivery as unconfirmed and leaves it to the user to check the reply before resending. Provider error text stays out of the activity log.

## Session isolation

Codex can restore earlier developer instructions when it resumes a session. Before dispatch the Hub locks a per-thread record under `secrets/codex-sessions` and consumes the previous proof. Only a matching completed turn can authorize another resume. The private record contains digests, guard flags and an optional history boundary. It contains no prompt, raw provider session ID or credentials. Preserve this directory with the Hub state. Deleting a record removes the evidence that a thread previously used app server when returning to CLI.

* Resume requires a matching session ID, resolved managed login and sign-in epoch, executable, account arguments and environment, Codex home, thread, project, root, working directory, model, developer instructions, MCP configuration, tool grants and permissions. Speed, effort and new message text may change. New children always receive the current Hub bearer. Only the exact generated loopback URL, its matching bearer and derived parts URL are normalized.
* A matching managed login can resume across actor and Hub restarts. An interrupted launch, a changed or unverifiable binding, or an unavailable record starts a new provider conversation within the same Backplane thread. Unmanaged default logins cannot prove identity. Guarded threads surface a writer conflict or missing session instead of automatically retrying with a blank conversation or unverified history.
* The server must confirm the expected idle thread, directory, approval policy and sandbox before receiving input. Session-wide tool approvals do not carry over to another RPC process. Active timed and project grants are still checked by the Hub when tools run.

### Short-lived process reuse experiment

Set `BACKPLANE_CODEX_WARM=1` in a disposable Hub's environment and choose App server. Leave it unset for one child per turn. The Hub can hold two idle Codex processes for up to 30 seconds each. They stay with the original actor and never transfer to another thread. Retaining an idle process costs memory and holds its session writer until shutdown.

Reuse requires the same verified provider session and launch configuration. The actor still runs account routing, policy, prompt, sandbox and permission checks before sending anything. Infinite Context, unverified or fallback logins, external MCP entries, an intervening tool call or a posted steer prevent reuse. The Hub discards the process when the launch no longer matches. An out-of-band edit of a CLI configuration file is not a supported way to refresh a running process. Leave reuse off when changing those files.

The local MCP bearer stays with its process. The Hub deactivates its generation while parked and restores it only after validating the next launch. The new turn gets a separate steering identifier and a fresh driver. A full stdin queue can cause a cold launch before dispatch. Once a warm request is enqueued the Hub never resends it automatically.

For a paired measurement use the Hub benchmark below with `--hub-case cold --hub-case warm`. Each case submits four text messages, then changes a project grant before the fifth. The output includes process IDs, milliseconds to the client's terminal event, and retained process RSS in KiB. The fourth-to-fifth transition must start a fresh provider session. `--hub-case warm-steer` checks steering on the reused child. `--hub-case warm-expire` waits for idle cleanup.

### Infinite Context

Backplane can start a fresh provider session for each turn and supply a condensed view of past messages. This is separate from resuming a Codex session. For a guarded thread the Hub builds the view from the verified range of the message log. The same range governs `memory_zoom` and `memory_search`. A new account, tool policy or permission boundary starts a new range. If the Hub cannot verify a login or safely read the range, the turn fails before dispatch. CLI-only threads retain the existing memory view.

Guarded recall includes opening user messages and assistant replies. Mid-turn posts are omitted from future recalled prompts because the post alone cannot establish delivery. This includes accepted follow-ups. Repeat a lasting instruction in the next opening message if needed.

### Focused offline regression

With existing Linux test artifacts for serde, serde_json, sha2 0.10 and toml, run from the worktree root. Use Python with websockets installed for the two mock runs. The harness requires permission to create a private network namespace and aborts if isolation fails.

```sh
cd native/host
python3 -IB ../../scripts/check-codex-driver.py
target/debug/offline-driver-tests --test-threads=1
for check in "--steer" "--isolation" "--rounds 1"; do
    python3 -IBu ../../scripts/bench-codex-transport.py --scratch "$PWD/target/debug" \
        --test-bin target/debug/offline-driver-tests --codex "$(command -v codex)" $check || exit 1
done
```

The small crate compiles the driver, profile builder, session guard and steering extension with one codegen unit. It substitutes the surrounding actor, journal, policy and Hub services. It does not run the full actor loop. The Linux Hub test `codex_rpc_steers_in_order_without_consuming_deferred_input` exercises the complete loop against a scripted child when the Hub test binary is available.

The ignored pipe test runs under the Python harness. With `--steer`, the mock holds the first model request open until the installed Codex server acknowledges the follow-up. The check requires one turn start, one steer, one matching completion, no interrupt and exactly one occurrence of the second message in the second model request. This is a delivery check for a successful exchange. A lost acknowledgment cannot establish exactly-once delivery.

The isolation matrix runs two separate processes per case with synthetic account metadata, a disposable home, a loopback MCP catalogue and a mock model. It checks the provider request for old messages, developer instructions and a withdrawn tool. The permissions case varies the interaction setting while keeping the subprocess read-only. Separate Rust tests simulate actual sandbox changes and mismatched server responses.

### Running the complete Hub path

Use a locally built, uninstalled Hub, Bun, Python with websockets.sync and
the local Codex executable. This Linux test exercises the client's WebSocket
RPC and durable Hub log in addition to the driver. It needs a private network
namespace. Use a private PID namespace as below so even an interrupted test
leaves no Hub or child running. The scratch directory must accept executables.

```sh
cd native/host
BP_NO_BOAT=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 \
    ../../scripts/cargo-q build --offline --locked -p backplane-hub \
    --bin backplane-hub --config 'profile.dev.package.backplane-hub.codegen-units=96' -j 1
unshare --pid --fork --kill-child --mount-proc -- python3 -IBu \
    ../../scripts/bench-codex-transport.py --hub-bin target/debug/backplane-hub \
    --codex "$(command -v codex)" --scratch "$PWD/target"
```

The stand-in reports a synthetic login, then runs the installed CLI with a
disposable home and a loopback model. Each of the fourteen steering cases receives the
first follow-up twice under one message ID. The model holds the opening
reply while the harness tries a second follow-up. The test requires one
app-server child, one running and completed turn, and two model requests
unless neither follow-up reaches the model. To run a subset, append one
or more `--hub-case` options, for example `--hub-case rejected --hub-case unsupported`.

| Case | What the second model request must contain |
| --- | --- |
| Direct RPC | Both follow-ups once in order |
| Send now from a held queue | Both once, with the queued item taken once |
| Mobile `message.send` over a new data/1 socket per attempt | Both once, with the same ID returned on retry |
| Mobile retry with a PNG | Both once, one image and the single file reference used by the driver |
| First acknowledgment lost after the CLI receives the request | Only the first follow-up, once |
| First acknowledgment released after the second message was refused | Only the first, once. The warning for message 2 precedes confirmation of message 1 |
| Wrong turn ID in the first acknowledgment | Both once, with only the second delivery confirmed |
| First reply arrives while the second request is pending | Both once, with no confirmation until the second request's own reply arrives |
| Stale expected turn ID rejected by the CLI | Only the second follow-up, once |
| Unsupported steering method | No second request. The Hub warns twice and attempts the method only once |
| Internal error substituted for a successful reply | Both once. First delivery remains unconfirmed |
| Changed effort, then original effort restored | Only the second follow-up, even after replaying the first client ID |
| Changed speed, then original speed restored | Only the second follow-up, even after replaying the first client ID |
| Changed project sandbox policy, then original policy restored | Only the second follow-up, even after replaying the first client ID |

Each steering case also reconnects to `thread.entries` and verifies the messages
and every steering notice against the Hub log. The image check verifies
that the visible post retains its original text and downloads the exact
original bytes with `attachment.get`. A missing acknowledgment
must leave the first delivery unconfirmed and warn that the second message
was never sent. The late-reply case waits out the actual 15-second timeout,
reads the warning over a fresh connection, then injects the old reply ahead
of the current one. This tests the phone protocol. It does not run the iOS UI
or use a production model, account or Hub.

Four additional Hub cases exercise process lifecycle. `--hub-case restart` and `--hub-case recall` use a synthetic managed profile and restart the Hub between turns. The second request must include the first message and the third must exclude earlier messages after a project grant changes. `--hub-case recall-steer` additionally checks an accepted and a refused follow-up, then verifies neither is injected into later prompts. `--hub-case interrupt` checks the actual stdio methods sent during Stop.

### Hub measurements with process reuse

Linux, Codex CLI 0.180.0, local model and synthetic account. Six rounds ran all six orderings of `--hub-case exec`, `--hub-case cold` and `--hub-case warm`. Times include the Hub and client WebSocket. The first four messages are identical in each case. The fifth exercises a grant change in both native modes. CLI receives an ordinary fifth message. CPU includes the complete five-message fixture and its startup and shutdown, so use the native pair for the CPU comparison.

| Driver | Median opening (6) | Median follow-up (18) | Median four-turn total | Median fixture CPU |
|---|---:|---:|---:|---:|
| CLI | 1033 ms | 556 ms | 2720 ms | 5.81 s |
| App server, fresh child | 978 ms | 599 ms | 2647 ms | 6.14 s |
| App server, reused child | 1009 ms | 244 ms | 1728 ms | 4.75 s |

The retained process had a median RSS of 158 MiB. RSS includes shared pages. These measurements exercise short, tool-free turns. They exclude real inference, account network latency and token costs. The tests require a fresh process and session after the grant change and verify that the old history stays out of the request.

## Offline comparison

On Linux, use an environment with Python 3.12, websockets 17.4, a locally installed Codex, and permission to create a private network namespace. From the checkout root run the following commands. Choose the test executable printed by Cargo if more than one exists.

```sh
cd native/host
BP_NO_BOAT=1 ../../scripts/cargo-q test --locked --offline --bin backplane-hub -- \
    agents::providers::codex:: codex_transport settings_inventory_is_all_still_reachable
test_bin=$(find "$PWD/target/debug/deps" -type f -name 'backplane_hub-*' -executable | head -1)
python3 -IBu ../../scripts/bench-codex-transport.py \
    --test-bin "$test_bin" --codex "$(command -v codex)" --scratch "$PWD/target" --rounds 8
```

The ignored test acts as a JSON-lines pipe to the actual compiled drivers. The Python harness invokes the local CLI with a disposable home and synthetic provider, a private loopback mock, and a second mock that requires a synthetic MCP bearer. It checks a tool listing, the model, high effort, developer instructions, a mock reply, conversation continuity and usage. It does not start a Hub or contact a real provider.

Each round alternates the order of the two drivers. Both run one fresh and three resumed Normal prompts. Dispatch time ends when the mock sees a generated request. Completion time ends when the compiled driver returns the terminal shape. These times include provider startup, MCP initialization and test pipe overhead and exclude shutdown, the Hub's other work, the network and model inference. The optional `--warm-probe` runs three additional RPC turns in an already open child with unchanged synthetic credentials. It bypasses the driver after startup and is an estimate of reuse potential only.

The separate speed checks start conversations at each of the three speeds and request the other two speeds. The final control switches a single conversation from CLI to app server and back. Add `--json` to print timing samples.

## Reference measurements

Linux, Codex CLI 0.180.0, ten alternating rounds with the compiled driver code in an isolated test crate. The same test pipe can also run inside the Hub test executable. The isolated run omits the actor and process supervisor. Values are milliseconds.

| Mode | Samples | Median dispatch | Median completion | p90 completion |
|---|---:|---:|---:|---:|
| CLI, new | 10 | 528.5 | 571.3 | 626.5 |
| App server, new | 10 | 549.7 | 579.2 | 606.5 |
| CLI, resumed | 30 | 327.0 | 363.9 | 404.2 |
| App server, resumed | 30 | 368.8 | 405.7 | 458.3 |
| Direct RPC with process reuse, exploratory | 30 | 40.4 | 65.1 | 96.7 |

CLI had lower median overhead. App server correctly applied all six changes between Normal, Fast and UltraFast. CLI reapplied the original speed in all six cases. Switching an existing Fast conversation to app server for one Normal turn and returning to CLI preserved the conversation and its saved Fast tier.

Before the isolation check, changing the MCP endpoint on resume produced a fresh authenticated tool listing from the new endpoint. A changed developer instruction marker on resume remained absent from the model request in both transports. The original developer message remained in history. The new guard starts a fresh session for both changes.
