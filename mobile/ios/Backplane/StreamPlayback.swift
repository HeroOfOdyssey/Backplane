import Security
import SwiftUI
import WebKit

enum StreamTurnPassword {
    private static var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "backplane.stream.turn",
         kSecAttrAccount as String: "credential"]
    }

    static func read() -> String {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var result: CFTypeRef?
        guard SecItemCopyMatching(request as CFDictionary, &result) == errSecSuccess,
              let data = result as? Data else { return "" }
        return String(decoding: data, as: UTF8.self)
    }

    static func write(_ password: String) {
        let request = query
        if password.isEmpty {
            SecItemDelete(request as CFDictionary)
            return
        }
        let data = Data(password.utf8)
        if SecItemUpdate(request as CFDictionary, [kSecValueData as String: data] as CFDictionary) == errSecItemNotFound {
            var create = request
            create[kSecValueData as String] = data
            create[kSecAttrAccessible as String] = kSecAttrAccessibleWhenUnlockedThisDeviceOnly
            SecItemAdd(create as CFDictionary, nil)
        }
    }
}

struct StreamRoute: Hashable {
    var owner: String? = nil
    var session: String? = nil
    var link: String? = nil

    static func browser(_ owner: String) -> Self {
        let parts = owner.split(separator: "~", maxSplits: 1)
        if parts.count == 2 { return Self(owner: String(parts[1]), link: String(parts[0])) }
        return Self(owner: owner)
    }

    var fields: [String: Any] {
        var fields: [String: Any] = [:]
        fields["owner"] = owner
        fields["session"] = session
        fields["link"] = link
        return fields
    }
}

struct StreamPlayback: UIViewRepresentable {
    let client: DataClient
    let route: StreamRoute
    let profile: BrowserQuality
    let dimensions: (CGSize?) -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }
    func makeUIView(context: Context) -> WKWebView {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.allowsInlineMediaPlayback = true
        config.mediaTypesRequiringUserActionForPlayback = []
        config.userContentController.add(context.coordinator, name: "playback")
        let source = Bundle.main.url(forResource: "stream-playback", withExtension: "js")
            .flatMap { try? String(contentsOf: $0, encoding: .utf8) }
        if let source {
            config.userContentController.addUserScript(WKUserScript(source: source, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        }
        let view = WKWebView(frame: .zero, configuration: config)
        view.navigationDelegate = context.coordinator
        view.isOpaque = false
        view.backgroundColor = .clear
        view.isUserInteractionEnabled = false
        view.scrollView.isScrollEnabled = false
        context.coordinator.view = view
        // The bundled page receives SDP through the native RPC and has no hub credentials.
        if source != nil { view.loadHTMLString(Self.page, baseURL: nil) }
        return view
    }
    func updateUIView(_ view: WKWebView, context: Context) {
        context.coordinator.parent = self
    }
    static func dismantleUIView(_ view: WKWebView, coordinator: Coordinator) {
        coordinator.stop()
        view.configuration.userContentController.removeScriptMessageHandler(forName: "playback")
        view.stopLoading()
    }

    private static let page = """
    <!doctype html><meta name="viewport" content="width=device-width,initial-scale=1">
    <meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'">
    <style>html,body{width:100%;height:100%;margin:0;overflow:hidden}video{width:100%;height:100%;object-fit:contain;display:block}</style>
    <video muted autoplay playsinline></video>
    <script>
    const video = document.querySelector('video');
    const post = body => window.webkit.messageHandlers.playback.postMessage(body);
    let accept, playback, ended = false;
    const abort = new AbortController();
    function size() {
      if (!ended && video.videoWidth && video.videoHeight)
        post({event:'size', width:video.videoWidth, height:video.videoHeight});
    }
    video.addEventListener('playing', size);
    video.addEventListener('resize', size);
    window.startPlayback = async function(iceServers) {
      try {
        playback = await BackplanePlayback.start(video, offer => new Promise(resolve => {
          accept = resolve;
          post({event:'offer', offer:{type:offer.type, sdp:offer.sdp}});
        }), {iceServers, signal: abort.signal, onState: state => {
          post({event:'state', state});
          if (state === 'connected') size();
        }});
        if (ended) playback.close();
      } catch (_) { post({event:'failed'}); }
    };
    window.setPlaybackAnswer = answer => { accept?.(answer); accept = null; };
    window.stopPlayback = () => { ended = true; abort.abort(); accept?.(null); accept = null; playback?.close(); video.srcObject = null; };
    </script>
    """

    @MainActor
    final class Coordinator: NSObject, WKScriptMessageHandler, WKNavigationDelegate {
        private struct Answer: Decodable {
            let answer: Description
            struct Description: Decodable {
                let type: String
                let sdp: String
            }
        }

        var parent: StreamPlayback
        weak var view: WKWebView?
        private let video = UUID().uuidString
        private var signaling: Task<Void, Never>?
        private var watchdog: Task<Void, Never>?
        private var reconnect: Task<Void, Never>?
        private var started = false
        private var stopped = false
        private var generation: Int

        init(_ parent: StreamPlayback) {
            self.parent = parent
            generation = parent.client.browserGeneration
        }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            guard !stopped else { return }
            watchdog = Task { [weak self] in
                try? await Task.sleep(for: .seconds(8))
                if !Task.isCancelled { self?.fail() }
            }
            send("startPlayback", arguments: ["servers": parent.profile.iceServers], script: "startPlayback(servers)")
        }

        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
            action.request.url?.absoluteString == "about:blank" ? .allow : .cancel
        }

        private func send(_ label: String, arguments: [String: Any], script: String) {
            view?.callAsyncJavaScript(script, arguments: arguments, in: nil, in: .page) { [weak self] result in
                if case .failure = result, label != "stopPlayback" { self?.fail() }
            }
        }

        private func request(_ operation: String) -> [String: Any] {
            var fields = parent.route.fields
            fields["op"] = operation
            fields["video"] = video
            fields["profile"] = parent.profile.videoProfile
            return fields
        }

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            guard !stopped, message.frameInfo.isMainFrame, let body = message.body as? [String: Any],
                  let event = body["event"] as? String else { return }
            switch event {
            case "offer":
                guard !started, let offer = body["offer"] as? [String: String], offer["type"] == "offer",
                      let sdp = offer["sdp"], sdp.utf8.count <= 64_000 else { return }
                started = true
                signaling = Task { [weak self] in
                    guard let self else { return }
                    await signal(offer)
                }
            case "size":
                if let width = body["width"] as? Int, let height = body["height"] as? Int,
                   width > 0, height > 0 {
                    watchdog?.cancel()
                    parent.dimensions(CGSize(width: CGFloat(width), height: CGFloat(height)))
                }
            case "state":
                reconnect?.cancel()
                switch body["state"] as? String {
                case "failed", "closed": fail()
                case "disconnected":
                    reconnect = Task { [weak self] in
                        try? await Task.sleep(for: .seconds(3))
                        if !Task.isCancelled { self?.fail() }
                    }
                default: break
                }
            case "failed": fail()
            default: break
            }
        }

        private func signal(_ offer: [String: String]) async {
            let client = parent.client
            do {
                var req = request("offer")
                req["offer"] = offer
                let answer: Answer = try await client.call("editor.stream.video", req)
                guard !Task.isCancelled, !stopped, client.browserGeneration == generation else { return }
                send("setPlaybackAnswer", arguments: ["answer": ["type": answer.answer.type, "sdp": answer.answer.sdp]],
                     script: "setPlaybackAnswer(answer)")
                while !Task.isCancelled {
                    try await Task.sleep(for: .milliseconds(800))
                    guard !stopped, client.browserGeneration == generation else { return }
                    _ = try await client.call("editor.stream.video", request("renew"), as: DEmpty.self)
                }
            } catch {
                if !Task.isCancelled { fail() }
            }
        }

        private func fail() {
            guard !stopped else { return }
            parent.dimensions(nil)
            stop()
        }

        func stop() {
            guard !stopped else { return }
            stopped = true
            signaling?.cancel()
            watchdog?.cancel()
            reconnect?.cancel()
            send("stopPlayback", arguments: [:], script: "stopPlayback()")
            let client = parent.client
            let params = request("stop"), current = generation
            if started {
                Task { @MainActor in
                    if client.browserGeneration == current {
                        _ = try? await client.call("editor.stream.video", params, as: DEmpty.self)
                    }
                }
            }
        }
    }
}
