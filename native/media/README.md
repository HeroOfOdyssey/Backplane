# Remote viewer video

The Browser, KiCad and SolidCraft viewers can use one-way WebRTC video during motion. Input, session control and JPEG snapshots stay on the existing hub connection. The browser source is the helper's latest JPEG. For editors, the owning hub captures the editor session's pixels. The selected preset or custom limits cap encoder resolution, frame rate and target bitrate.

## Editor hosts

Install the editor on the machine that owns the project. A remote viewer can run on desktop, web, iOS or Android. The host requirements depend on where the editor process runs.

- Linux uses a private display for each session. Install `Xvfb` and `xdotool`. The hub can run without a desktop login.
- Windows needs a signed-in interactive desktop. Capture and input target windows owned by the launched process.
- macOS needs macOS 14 or later and a signed-in graphical session. Grant Screen Recording and Accessibility access to the process running the hub.

If the host cannot capture the editor, use the built-in viewer. Both streaming transports depend on capture working.

## Signalling

The viewer sends an `editor.stream.video` request on its authenticated hub connection. For linked projects, the signed machine relay forwards signalling to the owning hub. A video ID is unique within the viewer connection.

- Send `op: "offer"` with `video`, `profile` (width, height, fps, kbps), `offer`, and exactly one source. Use `owner` for a browser or `session` for an editor. For a linked machine, send the machine's `link` separately from the unqualified source.
- Browser WebRTC clients send `offer: {type: "offer", sdp}` after setting a local description with a single recvonly video transceiver. They apply the returned `answer: {type: "answer", sdp}` directly. The answer includes all hub candidates and the end-of-candidates marker. The hub negotiates baseline H.264 with packetization mode 1. The native GPUI viewer uses str0m's direct API to exchange ICE credentials and DTLS fingerprints.
- Send `op: "renew"` with the same video ID, source, link and current profile every 800 ms. Send `op: "stop"` with the same routing fields when leaving the view. An unrenewed hub lease expires after four seconds.

The hub uses ICE Lite. The viewer starts connectivity checks and the hub learns its address from those checks. A client can send the offer immediately without waiting for local candidates or sending trickle updates. The video track uses SRTP, transport feedback and retransmissions.

GPUI keeps adaptive snapshots running until the first decoded frame. When motion stops, it closes the track and requests a fresh still. Hiding the pane drops the video peer even when background snapshots are enabled. An unavailable media route or an older hub leaves adaptive snapshots operational.

## Optional TURN relay

For a viewer on a network that blocks UDP, configure a TURN service reachable over TCP or TLS. The relay must have UDP connectivity to one of the hub's advertised addresses. The hub does not provide a TURN server. If neither the viewer nor its relay can reach a hub candidate, video falls back to snapshots.

The native desktop viewer reads these variables from its own process environment when starting a peer.

| Variable | Value |
| --- | --- |
| `BACKPLANE_TURN_URL` | `turns:relay.example:443?transport=tcp` for TLS or `turn:relay.example:3478?transport=tcp` for TCP. A `turn:` URL without a transport uses UDP. |
| `BACKPLANE_TURN_USERNAME` | The account issued to this device |
| `BACKPLANE_TURN_CREDENTIAL` | The corresponding TURN credential |

The desktop viewer validates the TLS server certificate against public trust roots. On the web, enter the relay details under Stream quality → Custom. They last for the current page session. In the mobile apps, use the stream settings. iOS stores the password in Keychain and Android protects it with Android Keystore. TURN credentials stay with the viewer and are never included in the hub RPC.

## Focused tests

Run from the repository root. The hub RPC smoke test needs a non-loopback network interface with local UDP connectivity.

```sh
(cd native/media && ../../scripts/cargo-q test --locked --features turn-client)
(cd native/gpui && ../../scripts/cargo-q test --bin backplane-gpui -- viewers::video viewers::browser::tests stream_policy stream_controls editor_stream)
(cd native/host && ../../scripts/cargo-q test --bin backplane-hub -- editor_stream video_frame frame_jpeg)
(cd native/host && ../../scripts/cargo-q test --bin backplane-hub -- --ignored video_frame_reaches_a_viewer_through_the_hub_rpc)
```

The browser fixture needs Chrome and the Node `playwright` package. It verifies decoded colors before and after a resize without starting a live hub.

```sh
(cd native/media && ../../scripts/cargo-q build --locked --example browser_video)
node native/media/examples/browser_video.cjs "${CARGO_TARGET_DIR:-native/media/target}/debug/examples/browser_video"
```

To exercise the forced relay test, configure the three variables above for a temporary, isolated local TURN server that permits loopback peers. The test disables direct sockets and checks decoded frames and a source resize through the relay.

```sh
(cd native/media && ../../scripts/cargo-q test --locked --features turn-client -- --ignored forced_turn_tcp)
```
