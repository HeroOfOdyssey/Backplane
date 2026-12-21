import SwiftUI

struct RemoteEditorTarget: Identifiable, Hashable {
    let project, file, kind: String
    let link: String?

    init(thread: DThread, file: String, kind: String) {
        project = thread.project
        self.file = file
        self.kind = kind
        let parts = thread.project.split(separator: "~", maxSplits: 1)
        link = parts.count == 2 ? String(parts[0]) : nil
    }

    var id: Self { self }
    var editor: String { kind == "mech" ? "solidcraft" : "kicad" }
    var label: String { kind == "mech" ? Tr.t("SolidCraft") : Tr.t("KiCad") }
    var fields: [String: Any] {
        var fields: [String: Any] = ["project": project, "editor": editor, "file": file, "kind": kind]
        fields["link"] = link
        return fields
    }
}

private struct EditorStreamCaps: Decodable { let available: Bool }

struct RemoteEditorMenu: View {
    let client: DataClient
    let target: RemoteEditorTarget
    let alternate: (() -> Void)?
    @State private var canStream = false
    @State private var opened = false

    var body: some View {
        Group {
            if canStream {
                Menu {
                    Button(Tr.k("native.stream.modestream")) { opened = true }
                    if let alternate { Button(Tr.k("solidcraft.web.open"), action: alternate) }
                } label: {
                    Label(target.label, systemImage: "chevron.down").font(.subheadline)
                }.accessibilityIdentifier("data.editor.stream")
            } else if let alternate {
                Button(Tr.k("solidcraft.web.open"), action: alternate).font(.subheadline)
            }
        }
        .task(id: "\(client.browserGeneration)|\(client.conn)|\(target.link ?? "")") {
            canStream = false
            guard client.conn == .online, client.has("editorStream") else { return }
            var fields: [String: Any] = [:]
            fields["link"] = target.link
            let caps: EditorStreamCaps? = try? await client.call("editor.stream.caps", fields)
            if !Task.isCancelled { canStream = caps?.available == true }
        }
        .fullScreenCover(isPresented: $opened) { RemoteEditorStream(client: client, target: target) }
    }
}

@MainActor @Observable
private final class RemoteEditorPage {
    private struct Started: Decodable {
        let session: String
        let width, height: Int
    }

    private struct Frame: Decodable {
        let revision: String
        let jpeg: String?
    }

    var session: String?
    var dimensions = CGSize(width: 16, height: 9)
    var video: CGSize?
    var jpeg: UIImage?
    var error = ""
    private var run = UUID()
    private var active = -Double.infinity
    private var lastChange = -Double.infinity
    private var input: AsyncStream<Void>.Continuation?
    private var pendingInput: [[String: Any]] = []
    private var revision = ""

    func watch(_ client: DataClient, _ target: RemoteEditorTarget) async {
        let key = UUID()
        run = key
        let generation = client.browserGeneration
        error = ""; video = nil; jpeg = nil; revision = ""; pendingInput.removeAll()
        var params = target.fields
        if let session { params["session"] = session }

        do {
            let result: Started = try await client.call("editor.stream.start", params)
            var regular: [String: Any] = ["session": result.session]
            regular["link"] = target.link
            defer {
                if run == key { input = nil }
                Task { @MainActor in
                    guard client.browserGeneration == generation else { return }
                    _ = try? await client.call("editor.stream.stop", regular, as: DEmpty.self)
                }
            }
            guard !Task.isCancelled, run == key, client.browserGeneration == generation else { return }
            session = result.session
            if result.width > 0 && result.height > 0 {
                dimensions = CGSize(width: CGFloat(result.width), height: CGFloat(result.height))
            }

            let (events, sender) = AsyncStream<Void>.makeStream(bufferingPolicy: .bufferingNewest(1))
            input = sender
            let inputs = Task { @MainActor in
                for await _ in events {
                    while !Task.isCancelled, run == key, !pendingInput.isEmpty {
                        let event = pendingInput.removeFirst()
                        _ = try? await client.call("editor.stream.input", regular.merging(event) { _, value in value }, as: DEmpty.self)
                    }
                }
            }
            defer { sender.finish(); inputs.cancel() }

            var presentation = ""
            var measured = Double(BrowserQuality.current.bitrate)
            while !Task.isCancelled, run == key, client.browserGeneration == generation {
                if video != nil {
                    revision = ""
                    try await Task.sleep(for: .milliseconds(200))
                    continue
                }
                let plan = BrowserQuality.current
                let started = ProcessInfo.processInfo.systemUptime
                let interacting = started - active < 0.85
                let recent = started - lastChange < 0.55
                let sharp = plan.sharpen && !interacting && !recent
                let fps = interacting || !plan.adaptive ? plan.fps : min(12, plan.fps)
                let interval = interacting || recent || !plan.adaptive ? 1.0 / Double(fps) : Double(plan.idle) / 1000
                let budget = min(measured, Double(plan.bitrate))
                let factor = sharp ? 100 : budget < 1500 ? 50 : budget < 4000 ? 75 : 100
                let quality = max(25, plan.quality - (100 - factor) / 2)
                let width = plan.width * factor / 100, height = plan.height * factor / 100
                let maxBytes = min(180_000, max(8192, Int(budget * 125 * interval)))
                let nextPresentation = "\(width)/\(height)/\(quality)/\(maxBytes)"
                var frameRequest = regular
                frameRequest["revision"] = nextPresentation == presentation ? revision : ""
                frameRequest["quality"] = quality
                frameRequest["maxWidth"] = width
                frameRequest["maxHeight"] = height
                frameRequest["maxBytes"] = maxBytes
                let frame: Frame = try await client.call("editor.stream.frame", frameRequest)
                guard !Task.isCancelled, run == key, client.browserGeneration == generation else { return }
                let elapsed = ProcessInfo.processInfo.systemUptime - started
                var pacing = interval
                if let encoded = frame.jpeg, let bytes = Data(base64Encoded: encoded), let image = UIImage(data: bytes) {
                    jpeg = image
                    presentation = nextPresentation
                    if revision != frame.revision {
                        lastChange = ProcessInfo.processInfo.systemUptime
                        revision = frame.revision
                    }
                    let kilobits = Double(bytes.count) * 0.008
                    if bytes.count >= 4096 {
                        let sample = kilobits / max(0.001, elapsed)
                        measured += (sample - measured) * (sample < measured ? 0.65 : 0.2)
                    }
                    pacing = max(pacing, kilobits / Double(plan.bitrate))
                }
                // Check activity promptly after a touch without polling the hub while idle.
                while !Task.isCancelled {
                    let now = ProcessInfo.processInfo.systemUptime
                    if now - started >= pacing || active >= started || video != nil { break }
                    try await Task.sleep(for: .milliseconds(35))
                }
            }
        } catch {
            if !Task.isCancelled && run == key {
                self.error = error.localizedDescription
                session = nil
                video = nil
            }
        }
    }

    func send(_ kind: String, _ args: [String: Any] = [:]) {
        guard let input else { return }
        active = ProcessInfo.processInfo.systemUptime
        var args = args
        args["kind"] = kind
        if kind == "move", pendingInput.last?["kind"] as? String == "move" {
            pendingInput[pendingInput.count - 1] = args
        } else {
            pendingInput.append(args)
        }
        input.yield(())
    }

    func key(_ key: String) {
        send("keyDown", ["key": key])
        send("keyUp", ["key": key])
    }
}

private struct RemoteEditorStream: View {
    let client: DataClient
    let target: RemoteEditorTarget
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scene
    @State private var page = RemoteEditorPage()
    @State private var quality = false
    @State private var retry = 0
    @State private var settings = 0
    @State private var secondary = false
    @State private var text = ""

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                GeometryReader { geometry in
                    let source = page.video ?? page.jpeg?.size ?? page.dimensions
                    let scale = min(geometry.size.width / source.width, geometry.size.height / source.height)
                    let size = CGSize(width: source.width * scale, height: source.height * scale)
                    ZStack {
                        BackplaneDesign.view
                        if let image = page.jpeg, page.video == nil {
                            Image(uiImage: image).resizable().frame(width: size.width, height: size.height)
                        }
                        if scene != .background, let session = page.session, page.error.isEmpty {
                            StreamPlayback(client: client, route: StreamRoute(session: session, link: target.link),
                                           profile: BrowserQuality.current) { page.video = $0 }
                                .id("\(session)|\(client.browserGeneration)|\(retry)|\(settings)")
                                .opacity(page.video == nil ? 0 : 1).allowsHitTesting(false)
                        }
                        if page.video != nil || page.jpeg != nil {
                            RemoteEditorGestures(size: size, button: secondary ? 3 : 1, page: page)
                                .frame(width: size.width, height: size.height)
                        }
                        if !page.error.isEmpty {
                            VStack {
                                Text(Tr.t(page.error)).multilineTextAlignment(.center)
                                Button(Tr.t("Retry")) { retry += 1 }
                            }.padding().background(.regularMaterial)
                        } else if page.video == nil && page.jpeg == nil {
                            ProgressView()
                        }
                    }
                }
                HStack {
                    Button(Tr.t("Esc")) { page.key("Escape") }
                    Button(Tr.t("Enter")) { page.key("Return") }
                    Button { page.send("scroll", ["delta": -1]) } label: { Image(systemName: "plus.magnifyingglass") }
                    Button { page.send("scroll", ["delta": 1]) } label: { Image(systemName: "minus.magnifyingglass") }
                    Button { secondary.toggle() } label: { Image(systemName: secondary ? "cursorarrow.rays" : "cursorarrow") }
                        .accessibilityLabel(Tr.k("native.stream.rightclick"))
                    TextField(Tr.k("native.stream.input"), text: $text).submitLabel(.send).onSubmit {
                        for char in text {
                            if char.isASCII, char.isLetter || char.isNumber { page.key(String(char)) }
                            else if char == " " { page.key("space") }
                        }
                        text = ""
                    }
                }.buttonStyle(.bordered).padding(8)
            }
            .navigationTitle(target.label)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(Tr.t("Done")) { dismiss() } }
                ToolbarItem(placement: .primaryAction) {
                    Button { quality = true } label: { Image(systemName: "slider.horizontal.3") }
                        .accessibilityLabel(Tr.k("native.stream.quality"))
                }
            }
            .sheet(isPresented: $quality, onDismiss: { page.video = nil; settings += 1 }) { BrowserQualitySheet() }
            .task(id: "\(client.browserGeneration)|\(scene == .background)|\(retry)") {
                if scene != .background { await page.watch(client, target) }
            }
        }
    }
}

private struct RemoteEditorGestures: View {
    let size: CGSize
    let button: Int
    let page: RemoteEditorPage
    @State private var pressedButton: Int?
    @State private var last = -Double.infinity

    var body: some View {
        Color.clear.contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0).onChanged { touch in
                if pressedButton == nil {
                    pressedButton = button
                    page.send("down", point(touch.location).merging(["button": button]) { _, value in value })
                } else {
                    let now = ProcessInfo.processInfo.systemUptime
                    if now - last >= 1.0 / 24 {
                        last = now
                        page.send("move", point(touch.location))
                    }
                }
            }.onEnded { touch in
                guard let pressedButton else { return }
                self.pressedButton = nil
                page.send("up", point(touch.location).merging(["button": pressedButton]) { _, value in value })
            })
    }

    private func point(_ location: CGPoint) -> [String: Any] {
        ["x": min(1, max(0, location.x / max(1, size.width))),
         "y": min(1, max(0, location.y / max(1, size.height)))]
    }
}
