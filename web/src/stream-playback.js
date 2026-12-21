// Shared receive-only video playback for the web app and native WebViews.
(() => {
  async function start(video, answer, { signal, iceServers = [], onState } = {}) {
    signal?.throwIfAborted();
    const peer = new RTCPeerConnection({ iceServers });
    function close() {
      signal?.removeEventListener("abort", close);
      peer.close();
      if (video.srcObject === stream) video.srcObject = null;
    }
    const stream = new MediaStream();
    signal?.addEventListener("abort", close, { once: true });
    peer.onconnectionstatechange = () => onState?.(peer.connectionState);
    peer.ontrack = ({ track }) => {
      if (track.kind !== "video") return;
      stream.addTrack(track);
      video.muted = true;
      video.playsInline = true;
      video.srcObject = stream;
      void video.play().catch(() => {});
    };
    try {
      peer.addTransceiver("video", { direction: "recvonly" });
      const offer = await peer.createOffer();
      await peer.setLocalDescription(offer);
      const remote = await answer({ type: "offer", sdp: peer.localDescription.sdp });
      signal?.throwIfAborted();
      if (remote?.type !== "answer" || typeof remote.sdp !== "string") throw new Error("Invalid video answer");
      await peer.setRemoteDescription(remote);
      return { close, stats: () => peer.getStats() };
    } catch (error) {
      close();
      throw error;
    }
  }

  globalThis.BackplanePlayback = { start };
})();
