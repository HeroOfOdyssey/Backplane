import SwiftUI

private struct BrowserWatch: Decodable {
    let sub: Int
    let owner: String?
    let tabs, drive: String
}

private struct BrowserTabs: Decodable {
    struct Tab: Decodable { let url: String; let title: String?; let active: Bool }
    let tabs: [Tab]
}

struct BrowserQuality {
    let bitrate, width, height, fps, quality, idle: Int
    let adaptive, sharpen: Bool

    var videoProfile: [String: Int] { ["width": width, "height": height, "fps": fps, "kbps": bitrate] }

    var iceServers: [[String: String]] {
        let defaults = UserDefaults.standard
        let urls = defaults.string(forKey: "browser.stream.turn")?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        guard ["turn:", "turns:"].contains(where: { urls.lowercased().hasPrefix($0) }) else { return [] }
        return [["urls": urls, "username": defaults.string(forKey: "browser.stream.turn.user") ?? "",
                 "credential": StreamTurnPassword.read()]]
    }

    static var current: Self {
        let defaults = UserDefaults.standard
        func value(_ key: String, _ fallback: Int, _ range: ClosedRange<Int>) -> Int {
            let n = defaults.object(forKey: "browser.stream." + key) as? Int ?? fallback
            return min(range.upperBound, max(range.lowerBound, n))
        }
        func preset(_ bitrate: Int, _ width: Int, _ fps: Int, _ quality: Int) -> Self {
            Self(bitrate: bitrate, width: width, height: width * 9 / 16, fps: fps, quality: quality, idle: 700, adaptive: true, sharpen: true)
        }
        switch defaults.string(forKey: "browser.stream.mode") {
        case "Data saver": return preset(1200, 960, 15, 65)
        case "Responsive": return preset(8000, 1600, 60, 72)
        case "High quality": return preset(16000, 2560, 60, 92)
        case "Balanced": return preset(5000, 1600, 30, 78)
        case "Custom":
            return Self(bitrate: value("kbps", 8000, 250...50000), width: value("width", 1920, 320...3840),
                        height: value("height", 1080, 120...2160), fps: value("fps", 30, 1...60), quality: value("quality", 80, 15...95),
                        idle: value("idle", 700, 100...2000),
                        adaptive: defaults.object(forKey: "browser.stream.adaptive") as? Bool ?? true,
                        sharpen: defaults.object(forKey: "browser.stream.sharp") as? Bool ?? true)
        default: return preset(8000, 1920, 30, 80)
        }
    }
}

struct BrowserQualitySheet: View {
    @AppStorage("browser.stream.mode") private var mode = "Automatic"
    @AppStorage("browser.stream.kbps") private var rate = 8000
    @AppStorage("browser.stream.width") private var width = 1920
    @AppStorage("browser.stream.height") private var height = 1080
    @AppStorage("browser.stream.fps") private var fps = 30
    @AppStorage("browser.stream.quality") private var quality = 80
    @AppStorage("browser.stream.idle") private var idle = 700
    @AppStorage("browser.stream.adaptive") private var adaptive = true
    @AppStorage("browser.stream.sharp") private var sharp = true
    @AppStorage("browser.stream.turn") private var turn = ""
    @AppStorage("browser.stream.turn.user") private var turnUser = ""
    @State private var turnPassword = ""
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            Form {
                Picker(Tr.t("Stream quality"), selection: $mode) {
                    ForEach(["Automatic", "Data saver", "Balanced", "Responsive", "High quality", "Custom"], id: \.self) {
                        Text(Tr.t($0)).tag($0)
                    }
                }
                if mode == "Custom" {
                    Stepper(Tr.t("Max bitrate (kbps)") + " · " + String(rate), value: $rate, in: 250...50000, step: 250)
                    Stepper(Tr.t("Max width (px)") + " · " + String(width), value: $width, in: 320...3840, step: 160)
                    Stepper(Tr.t("Max height (px)") + " · " + String(height), value: $height, in: 120...2160, step: 120)
                    Stepper(Tr.t("Max frame rate") + " · " + String(fps), value: $fps, in: 1...60, step: 1)
                    Stepper(Tr.t("Image quality (%)") + " · " + String(quality), value: $quality, in: 15...95, step: 5)
                    Stepper(Tr.t("Idle check (ms)") + " · " + String(idle), value: $idle, in: 100...2000, step: 100)
                    Toggle(Tr.t("Adaptive frame rate"), isOn: $adaptive)
                    Toggle(Tr.t("Sharpen when idle"), isOn: $sharp)
                }
                DisclosureGroup(Tr.k("native.stream.turnserver")) {
                    TextField(Tr.k("native.stream.turnserver"), text: $turn)
                        .textInputAutocapitalization(.never).autocorrectionDisabled().keyboardType(.URL)
                    TextField(Tr.k("native.stream.turnusername"), text: $turnUser)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                    SecureField(Tr.k("native.stream.turnpassword"), text: $turnPassword)
                }
            }.navigationTitle(Tr.t("Stream quality")).navigationBarTitleDisplayMode(.inline)
                .onAppear { turnPassword = StreamTurnPassword.read() }
                .onDisappear { StreamTurnPassword.write(turnPassword) }
                .toolbar { Button(Tr.t("Done")) { dismiss() } }
        }
    }
}

// Each visible thread watches metadata only. The full browser also leases frames.
// One outstanding GET and one buffered wakeup prevent out-of-order paints over a slow link.
@MainActor @Observable
final class BrowserPane {
    var owner = ""
    var drive = ""
    var url = ""
    var title = ""
    var ready = false
    var frame: UIImage?
    var videoSize: CGSize?
    func videoChanged(_ size: CGSize?) { videoSize = size; if size == nil { refresh() } }
    var unavailable = false
    var error = ""
    var switching = false
    var driving: Bool { ready && drive == "takeover" }
    @ObservationIgnored private var frames: AsyncStream<Void>.Continuation?
    @ObservationIgnored private var token = UUID()
    @ObservationIgnored private var queue: [(String, [String: Any])] = []
    @ObservationIgnored private var sending = false

    @ObservationIgnored private var interaction = -Double.infinity
    @ObservationIgnored private var lastChange = -Double.infinity
    func refresh() { frames?.yield(()) }

    private func tabs(_ raw: String) {
        let active = (try? JSONDecoder().decode(BrowserTabs.self, from: Data(raw.utf8)))?.tabs.first { $0.active }
        url = active?.url ?? ""
        title = active?.title ?? ""
    }

    func receive(_ info: [String: Any]) {
        if let raw = info["browser.tabs." + owner] as? String { tabs(raw) }
        if let mode = info["drive." + owner] as? String { drive = mode }
    }

    func watch(_ client: DataClient, thread: String, show: Bool) async {
        let key = UUID(), generation = client.browserGeneration
        token = key
        ready = false; frame = nil; videoSize = nil; drive = ""; unavailable = false; error = ""
        queue.removeAll(); sending = false; switching = false
        guard client.conn == .online else { return }
        var sub = 0
        defer {
            client.browserPanes[key] = nil
            if token == key { ready = false; frames = nil }
            if sub != 0 {
                Task { @MainActor in
                    if generation == client.browserGeneration, client.conn == .online {
                        _ = try? await client.call("unsubscribe", ["sub": sub], as: DEmpty.self)
                    }
                }
            }
        }
        owner = thread
        if client.has("browserTabs") {
            while !Task.isCancelled, token == key, generation == client.browserGeneration {
                if let r: BrowserWatch = try? await client.call("subscribe", ["topic": "browser", "thread": thread]) {
                    sub = r.sub
                    guard !Task.isCancelled, token == key, generation == client.browserGeneration else { return }
                    owner = r.owner ?? thread; drive = r.drive; tabs(r.tabs)
                    break
                }
                unavailable = true
                try? await Task.sleep(for: .seconds(2))
            }
        }
        guard !Task.isCancelled, token == key, generation == client.browserGeneration else { return }
        client.browserPanes[key] = self
        ready = true; unavailable = false
        let (events, signal) = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
        if show { frames = signal; refresh() }
        // The lease expires after 2.5 s. A heartbeat also recovers a missed shot or a helper restart.
        lastChange = -Double.infinity
        interaction = -Double.infinity
        let beat = Task {
            while show && !Task.isCancelled {
                let limits = BrowserQuality.current
                let now = ProcessInfo.processInfo.systemUptime
                let recent = now - interaction < 0.85 || now - lastChange < 0.55
                let interval = recent || !limits.adaptive ? 1000 / limits.fps : limits.idle
                try? await Task.sleep(for: .milliseconds(interval))
                signal.yield(())
            }
        }
        defer { beat.cancel(); signal.finish() }
        var tag: String?
        var source: String?
        var next = 0.0
        var delivery = 8000.0
        for await _ in events {
            let wait = next - ProcessInfo.processInfo.systemUptime
            if wait > 0 { try? await Task.sleep(for: .seconds(wait)) }
            guard !Task.isCancelled, token == key, let link = client.link, let auth = Pairing.token(link) else { break }
            if videoSize != nil { continue }
            let plan = BrowserQuality.current
            let start = ProcessInfo.processInfo.systemUptime
            let active = start - interaction < 0.85
            let sharp = plan.sharpen && !active && start - lastChange > 0.55
            let budget = min(delivery, Double(plan.bitrate))
            let scale = sharp ? 100 : (budget < 1500 ? 50 : budget < 4000 ? 75 : 100)
            let byteLimit = max(1024, plan.bitrate * plan.idle / 8)
            let query = [URLQueryItem(name: "max_bytes", value: String(byteLimit)),
                         URLQueryItem(name: "quality", value: String(max(15, plan.quality - (100 - scale) / 2))),
                         URLQueryItem(name: "max_width", value: String(plan.width * scale / 100)),
                         URLQueryItem(name: "max_height", value: String(plan.height * scale / 100))]
            guard let address = Pairing.http(link, path: "/bots/\(owner)/screen.jpg", query: query, token: false) else { break }
            var request = URLRequest(url: address, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 6)
            request.setValue("Bearer " + auth, forHTTPHeaderField: "Authorization")
            request.setValue(tag, forHTTPHeaderField: "If-None-Match")
            let result = await Self.load(request)
            guard !Task.isCancelled, token == key, generation == client.browserGeneration else { return }
            let fps = active || !plan.adaptive ? plan.fps : min(12, plan.fps)
            next = start + 1 / Double(fps)
            unavailable = result == nil
            guard let result else { next = start + 0.5; continue }
            if let image = result.image {
                frame = image
                tag = result.tag
                let now = ProcessInfo.processInfo.systemUptime
                if result.source != source { lastChange = now; source = result.source }
                let kilobits = Double(result.bytes) * 0.008
                next = max(next, start + min(2, kilobits / Double(plan.bitrate)))
                if result.bytes >= 4096 {
                    let sample = kilobits / max(0.001, now - start)
                    delivery += (sample - delivery) * (sample < delivery ? 0.65 : 0.2)
                }
            }
        }
    }

    nonisolated private static func load(_ request: URLRequest) async -> (image: UIImage?, tag: String?, source: String?, bytes: Int)? {
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              let http = response as? HTTPURLResponse else { return nil }
        if http.statusCode == 304 || http.statusCode == 204 { return (nil, nil, nil, 0) }
        guard http.statusCode == 200, let image = UIImage(data: data) else { return nil }
        return (await image.byPreparingForDisplay() ?? image, http.value(forHTTPHeaderField: "ETag"),
                http.value(forHTTPHeaderField: "X-Backplane-Frame-Id"), data.count)
    }

    func send(_ client: DataClient, _ thread: String, _ op: String, _ args: [String: Any] = [:]) {
        guard ready, client.conn == .online, !switching, driving || op == "takeover" else { return }
        interaction = ProcessInfo.processInfo.systemUptime
        refresh()
        let generation = client.browserGeneration, key = token
        if op == "takeover" || op == "handback" || op == "answer" { switching = true }
        // Fold only consecutive motion. Taps, text and control transitions are ordering barriers.
        if op == "scroll", let last = queue.last, last.0 == op {
            var combined = args
            for axis in ["dx", "dy"] { combined[axis] = (last.1[axis] as? CGFloat ?? 0) + (args[axis] as? CGFloat ?? 0) }
            queue.removeLast(); queue.append((op, combined))
        } else {
            if op == "mouse", args["type"] as? String == "move", queue.last?.1["type"] as? String == "move" { queue.removeLast() }
            queue.append((op, args))
        }
        guard !sending else { return }
        sending = true; error = ""
        Task {
            defer { if token == key { sending = false; switching = false } }
            while !queue.isEmpty, token == key, generation == client.browserGeneration, client.conn == .online {
                let (action, fields) = queue.removeFirst()
                do {
                    if action == "answer" {
                        var answer = fields
                        answer["thread"] = thread
                        _ = try await client.call("ask.answer", answer, as: DEmpty.self)
                        continue
                    }
                    try await client.browser(thread, action, fields)
                    guard token == key else { return }
                    if action == "takeover" { if drive != "teach" { drive = "takeover" }; switching = false }
                    if action == "handback" { drive = ""; switching = false }
                } catch {
                    if token == key { self.error = error.localizedDescription; queue.removeAll() }
                    return
                }
            }
        }
    }
}

struct BrowserEntry: View {
    let client: DataClient
    let thread: DThread
    @State private var page = BrowserPane()
    @State private var opened = false
    var body: some View {
        let ask = client.entries[thread.id]?.last { $0.ask?.kind == "browser" && $0.ask?.isOpen == true }?.ask
        VStack(spacing: 0) {
            if ask != nil || !page.drive.isEmpty || !page.url.isEmpty {
                Button { opened = true } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "globe")
                        Text(Tr.t("Browser")).dui(14, weight: .semibold)
                        Text(ask != nil ? Tr.k("state.needsyou") : page.driving ? Tr.t("You have the browser") : streamed(page.title.isEmpty ? page.url : page.title))
                            .foregroundStyle(.secondary).lineLimit(1)
                        Spacer(minLength: 0)
                        Image(systemName: "chevron.right").font(.caption.bold())
                    }.padding(.horizontal, 16).frame(minHeight: 44).background(BackplaneDesign.accent.opacity(0.09))
                }.accessibilityIdentifier("data.browser.open")
            }
        }
        .task(id: client.conn) { await page.watch(client, thread: thread.id, show: false) }
        .fullScreenCover(isPresented: $opened) {
            DataBrowserTab(client: client, thread: thread, close: { opened = false })
        }
    }
}

struct DataBrowserTab: View {
    let client: DataClient
    let thread: DThread
    var close: (() -> Void)? = nil
    @State private var page = BrowserPane()
    @State private var address = ""
    @State private var typing = false
    @State private var retry = 0
    @FocusState private var editing: Bool
    @Environment(\.scenePhase) private var scene
    @State private var review = false
    @State private var qualitySheet = false
    @State private var videoSettings = 0
    private var control: Bool { page.driving && !page.switching && client.conn == .online }
    private var ask: DAsk? { client.entries[thread.id]?.last { $0.ask?.isOpen == true && $0.ask?.kind == "browser" }?.ask }
    private func send(_ op: String, _ args: [String: Any] = [:]) { page.send(client, thread.id, op, args) }
    private func press(_ key: String) { send("press", ["key": key]) }

    var body: some View {
        VStack(spacing: 0) {
            header
            if let ask {
                Label(streamed(ask.question), systemImage: "person.crop.circle.badge.clock")
                    .font(.footnote).lineLimit(2).padding(.horizontal, 12).padding(.bottom, 8)
            }
            if !page.error.isEmpty { Text(Tr.t(page.error)).font(.caption).foregroundStyle(BackplaneDesign.bad).padding(6) }
            GeometryReader { geo in
                ZStack {
                    BackplaneDesign.view
                    if scene != .background && page.ready && client.conn == .online && client.has("editorStream") {
                        StreamPlayback(client: client, route: .browser(page.owner),
                                       profile: BrowserQuality.current, dimensions: page.videoChanged)
                            .id("\(page.owner)|\(client.browserGeneration)|\(retry)|\(videoSettings)")
                            .opacity(page.videoSize == nil ? 0 : 1)
                            .allowsHitTesting(false)
                    }
                    if let size = page.videoSize {
                        BrowserSurface(frame: nil, dimensions: size, enabled: control, send: send)
                    } else if let frame = page.frame, !page.unavailable {
                        BrowserSurface(frame: frame, dimensions: frame.size, enabled: control, send: send)
                    } else if client.conn != .online || page.unavailable {
                        VStack(spacing: 12) {
                            Image(systemName: "wifi.exclamationmark").font(.title)
                            Text(Tr.k(client.conn == .online ? "web.browser.unavailable" : "web.browser.interrupted")).multilineTextAlignment(.center)
                            if client.conn == .online { Button(Tr.t("Retry")) { retry += 1 } }
                        }.foregroundStyle(.secondary).padding()
                    } else { ProgressView(Tr.k("web.browser.loading")) }
                }.task(id: "\(control)-\(geo.size)") {
                    guard control, geo.size.width >= 64, geo.size.height >= 64 else { return }
                    try? await Task.sleep(for: .milliseconds(180))
                    if !Task.isCancelled { send("viewport", ["width": Int(geo.size.width), "height": Int(geo.size.height), "mobile": true]) }
                }
            }
            Divider()
            controls
        }
        .background(BackplaneDesign.panel)
        .task(id: "\(thread.id)|\(client.usingKey)|\(client.conn)|\(scene == .background)|\(retry)") {
            if scene != .background { await page.watch(client, thread: thread.id, show: true) }
        }
        .sheet(isPresented: $qualitySheet, onDismiss: { page.videoChanged(nil); videoSettings += 1 }) { BrowserQualitySheet() }
        .alert(Tr.t("Hand back"), isPresented: $review, presenting: ask) { question in
            ForEach(question.options) { choice in
                Button(pauseLabel(choice)) { send("answer", ["ask": question.id, "answer": choice.id]) }
            }
            Button(Tr.t("Cancel"), role: .cancel) {}
        } message: { question in Text(streamed(question.question)) }
        .onChange(of: ask?.id) { _, _ in review = false }
        .onChange(of: page.url) { _, value in if !editing { address = value } }
        .onChange(of: control) { _, enabled in if !enabled { typing = false; editing = false; review = false } }
        .onChange(of: editing) { _, active in if active { typing = false } else { address = page.url } }
    }

    private var header: some View {
        HStack(spacing: 8) {
            if let close { icon("xmark", "Close", "close", close) }
            icon("slider.horizontal.3", "Stream quality", "quality") { qualitySheet = true }
            if control && !client.streamer {
                TextField(Tr.t("Address"), text: $address)
                    .keyboardType(.URL).textInputAutocapitalization(.never).autocorrectionDisabled().submitLabel(.go)
                    .focused($editing).onSubmit(navigate).accessibilityIdentifier("data.browser.url")
                    .font(.subheadline).padding(10).dbox()
            } else {
                Text(streamed(page.url.isEmpty ? Tr.t("Browser") : page.url)).font(.subheadline).lineLimit(1)
                    .frame(maxWidth: .infinity, alignment: .leading).padding(10).dbox().textSelection(.enabled)
            }
            if editing {
                Button(Tr.t("Go"), action: navigate).accessibilityIdentifier("data.browser.go")
            } else if page.drive == "teach" {
                Text(Tr.t("Recording")).font(.caption)
            } else {
                Button {
                    typing = false
                    if page.driving && ask != nil { review = true }
                    else { send(page.driving ? "handback" : "takeover") }
                } label: {
                    Text(page.driving ? Tr.t("Hand back") : Tr.t("Take over"))
                        .font(.subheadline.weight(.semibold)).lineLimit(1).minimumScaleFactor(0.8)
                        .padding(.horizontal, 12).frame(height: 40)
                }
                .buttonStyle(.borderedProminent).controlSize(.mini)
                .disabled(!page.ready || page.switching || client.conn != .online)
                .accessibilityIdentifier(page.driving ? "data.browser.handback" : "data.browser.takeover")
            }
        }.padding(.horizontal, 8).frame(minHeight: 54)
    }

    private func pauseLabel(_ choice: DOption) -> String {
        switch choice.id {
        case "continue": Tr.k("teach.choice.continue")
        case "confirm": Tr.k("teach.choice.confirm")
        case "skip": Tr.k("teach.choice.skip")
        case "stop": Tr.k("teach.choice.stop")
        default: streamed(choice.label)
        }
    }

    private func navigate() {
        guard !address.trimmingCharacters(in: .whitespaces).isEmpty else { return }
        send("navigate", ["url": pageUrl(address)]); editing = false
    }

    private func icon(_ symbol: String, _ label: String, _ id: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) { Image(systemName: symbol).frame(width: 44, height: 44).contentShape(Rectangle()) }
            .accessibilityLabel(Tr.t(label)).accessibilityIdentifier("data.browser." + id)
    }

    @ViewBuilder private var controls: some View {
        if typing {
            HStack(spacing: 0) {
                BrowserKeys(send: { send("type", ["text": $0]) }, press: press).frame(width: 42, height: 44)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 0) {
                        ForEach(BrowserInput.keyButtons.indices, id: \.self) { i in
                            let b = BrowserInput.keyButtons[i]
                            Button(b.0) { press(b.1) }.frame(width: 42, height: 44).accessibilityIdentifier("data.browser.key." + b.1)
                        }
                    }
                }
                icon("keyboard.chevron.compact.down", "Done", "hide") { typing = false }
            }.padding(.horizontal, 6)
        } else if control {
            HStack(spacing: 2) {
                icon("chevron.left", "Back", "back") { send("toolbar", ["command": "back"]) }
                icon("chevron.right", "Forward", "forward") { send("toolbar", ["command": "forward"]) }
                icon("arrow.clockwise", "Reload", "reload") { send("toolbar", ["command": "reload"]) }
                Spacer()
                PasteButton(payloadType: String.self) { if let text = $0.first { send("type", ["text": text]) } }
                    .labelStyle(.iconOnly).accessibilityIdentifier("data.browser.paste")
                icon("keyboard", "Keyboard", "keyboard") { editing = false; typing = true }
            }.padding(.horizontal, 10).frame(minHeight: 50)
        } else {
            Label(Tr.k(page.drive == "teach" ? "gpui.browser.recording" : "web.browser.agent"), systemImage: "globe")
                .font(.footnote).foregroundStyle(.secondary).padding(12)
        }
    }
}

// Keep marked text local until the IME commits. Never echo login text in a second field.
private struct BrowserKeys: UIViewRepresentable {
    let send: (String) -> Void
    let press: (String) -> Void
    func makeUIView(context: Context) -> UITextField {
        let field = KeyField()
        field.press = press
        field.autocorrectionType = .no; field.autocapitalizationType = .none
        field.smartQuotesType = .no; field.smartDashesType = .no; field.spellCheckingType = .no
        field.textColor = .clear; field.text = BrowserInput.sentinel
        field.accessibilityIdentifier = "data.browser.keys"
        field.accessibilityLabel = Tr.t("Keyboard")
        field.delegate = context.coordinator
        field.addTarget(context.coordinator, action: #selector(Coordinator.changed(_:)), for: .editingChanged)
        DispatchQueue.main.async { field.becomeFirstResponder() }
        return field
    }
    func updateUIView(_ field: UITextField, context: Context) {}
    private final class KeyField: UITextField {
        var press: ((String) -> Void)?
        override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
            let arrows: [UIKeyboardHIDUsage: String] = [
                .keyboardLeftArrow: "ArrowLeft", .keyboardRightArrow: "ArrowRight",
                .keyboardUpArrow: "ArrowUp", .keyboardDownArrow: "ArrowDown", .keyboardTab: "Tab"
            ]
            var rest = presses
            for p in presses where markedTextRange == nil {
                if let code = p.key?.keyCode, let key = arrows[code] {
                    press?(key)
                    rest.remove(p)
                }
            }
            if !rest.isEmpty { super.pressesBegan(rest, with: event) }
        }
    }
    func makeCoordinator() -> Coordinator { Coordinator(self) }
    final class Coordinator: NSObject, UITextFieldDelegate {
        let keys: BrowserKeys
        init(_ keys: BrowserKeys) { self.keys = keys }
        @objc func changed(_ field: UITextField) {
            guard field.markedTextRange == nil else { return }
            let value = field.text ?? ""
            if value.isEmpty { keys.press("Backspace") }
            else if value != BrowserInput.sentinel { keys.send(value.replacingOccurrences(of: BrowserInput.sentinel, with: "")) }
            field.text = BrowserInput.sentinel
        }
        func textFieldShouldReturn(_ textField: UITextField) -> Bool { keys.press("Enter"); return false }
    }
}

private struct BrowserSurface: View {
    let frame: UIImage?
    let dimensions: CGSize
    let enabled: Bool
    let send: (String, [String: Any]) -> Void
    @State private var origin: Date?
    @State private var drag = false
    @State private var mouse = false
    @State private var sent = CGSize.zero
    @State private var last: (Date, CGPoint)?
    @State private var feedback: CGPoint?
    @State private var fling: Task<Void, Never>?

    var body: some View {
        GeometryReader { geo in
            let scale = min(geo.size.width / dimensions.width, geo.size.height / dimensions.height)
            let size = CGSize(width: dimensions.width * scale, height: dimensions.height * scale)
            Group {
                if let frame { Image(uiImage: frame).resizable() }
                else { Color.clear }
            }.frame(width: size.width, height: size.height)
                .overlay(alignment: .topLeading) {
                    if let feedback {
                        Circle().fill(.blue.opacity(0.3)).overlay(Circle().stroke(.white, lineWidth: 2))
                            .frame(width: 32, height: 32).position(feedback).allowsHitTesting(false)
                            .task(id: feedback) { try? await Task.sleep(for: .milliseconds(230)); if !Task.isCancelled { self.feedback = nil } }
                    }
                }
                .contentShape(Rectangle()).gesture(gesture(size)).allowsHitTesting(enabled)
                .accessibilityElement(children: .ignore).accessibilityLabel(Tr.t("Browser"))
                .accessibilityIdentifier("data.browser.frame")
                .position(x: geo.size.width / 2, y: geo.size.height / 2)
        }
        .onDisappear { fling?.cancel() }
        .onChange(of: enabled) { _, _ in fling?.cancel(); last = nil; reset() }
    }

    private func reset() { origin = nil; drag = false; mouse = false; sent = .zero }
    private func gesture(_ size: CGSize) -> some Gesture {
        func point(_ p: CGPoint) -> [String: Any] {
            let (x, y) = BrowserInput.point(p.x, p.y, width: size.width, height: size.height)
            return ["x": x, "y": y]
        }
        func pointer(_ p: CGPoint, _ type: String) { var data = point(p); data["type"] = type; send("mouse", data) }
        func wheel(_ p: CGPoint, _ x: CGFloat, _ y: CGFloat) {
            var data = point(p); data["shown"] = size.width; data["dx"] = -x; data["dy"] = -y; send("scroll", data)
        }
        return DragGesture(minimumDistance: 0).onChanged { g in
            guard enabled else { return }
            if origin == nil { fling?.cancel(); origin = g.time }
            let t = g.translation
            if !drag {
                guard hypot(t.width, t.height) >= BrowserInput.slop else { return }
                drag = true; last = nil
                mouse = g.time.timeIntervalSince(origin ?? g.time) > 0.42
                if mouse { pointer(g.startLocation, "down") }
            }
            if mouse { pointer(g.location, "move") }
            else { wheel(g.startLocation, t.width - sent.width, t.height - sent.height); sent = t }
        }.onEnded { g in
            defer { reset() }
            guard enabled else { return }
            if mouse { pointer(g.location, "up"); return }
            if drag {
                let t = g.translation
                wheel(g.startLocation, t.width - sent.width, t.height - sent.height)
                let dx = g.predictedEndTranslation.width - t.width, dy = g.predictedEndTranslation.height - t.height
                fling = Task { @MainActor in
                    var factor = min(0.18, size.height * 0.22 / max(1, hypot(dx, dy)))
                    while !Task.isCancelled && hypot(dx, dy) * factor > 1 {
                        wheel(g.startLocation, dx * factor, dy * factor); factor *= 0.8
                        try? await Task.sleep(for: .milliseconds(24))
                    }
                }
            } else {
                let p = g.location
                var data = point(p)
                if let prev = last, g.time.timeIntervalSince(prev.0) < 0.32, hypot(p.x - prev.1.x, p.y - prev.1.y) < 22 {
                    data["secondTap"] = true; last = nil
                } else { last = (g.time, p) }
                feedback = p; send("click", data)
            }
        }
    }
}
