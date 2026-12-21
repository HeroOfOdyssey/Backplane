// Smoke test a real browser's SDP, ICE, DTLS, RTP, decoder and source resizing.
const { chromium } = require("playwright");
const { spawn } = require("node:child_process");
const { createInterface } = require("node:readline");
const { once } = require("node:events");
const assert = require("node:assert/strict");

(async () => {
  const browser = await chromium.launch({ channel: "chrome" });
  const server = spawn(process.argv[2], [], { stdio: ["pipe", "pipe", "inherit"] });
  try {
    const page = await browser.newPage();
    const offer = await page.evaluate(async () => {
      const peer = window.peer = new RTCPeerConnection();
      const video = document.body.appendChild(document.createElement("video"));
      video.muted = true;
      video.autoplay = true;
      peer.ontrack = event => { video.srcObject = new MediaStream([event.track]); };
      peer.addTransceiver("video", { direction: "recvonly" });
      await peer.setLocalDescription(await peer.createOffer());
      return peer.localDescription.toJSON();
    });
    const lines = createInterface({input: server.stdout});
    server.stdin.end(JSON.stringify(offer) + "\n");
    const [line] = await Promise.race([
      once(lines,"line"),
      once(server,"exit").then(() => { throw Error("No SDP answer"); }),
    ]);
    const answer = JSON.parse(line);
    assert.match(answer.sdp, /a=ice-lite/);
    assert.match(answer.sdp, /a=end-of-candidates/);
    await page.evaluate(answer => window.peer.setRemoteDescription(answer), answer);
    for (const [width,channel] of [[320,0], [256,2]]) {
      await page.waitForFunction(([width,channel]) => {
        const v = document.querySelector("video");
        if (v.videoWidth !== width || v.videoHeight !== 180) return false;
        const canvas = document.createElement("canvas").getContext("2d");
        canvas.drawImage(v,0,0,1,1);
        return canvas.getImageData(0,0,1,1).data[channel] > 180;
      }, [width,channel], {timeout: 5000});
    }
    console.log("Decoded H264 video at 320×180 and 256×180 in Chromium.");
  } finally {
    server.kill();
    await browser.close();
  }
})().catch(error => { console.error(error); process.exitCode = 1; });
