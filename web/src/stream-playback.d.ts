declare const BackplanePlayback: {
  start(
    video: HTMLVideoElement,
    answer: (offer: RTCSessionDescriptionInit) => Promise<RTCSessionDescriptionInit>,
    options?: {
      signal?: AbortSignal;
      iceServers?: RTCIceServer[];
      onState?: (state: RTCPeerConnectionState) => void;
    }
  ): Promise<{close(): void; stats(): Promise<RTCStatsReport>}>;
};
