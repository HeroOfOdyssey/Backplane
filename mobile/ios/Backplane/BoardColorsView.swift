import SwiftUI

@MainActor @Observable final class BoardColors {
    static let shared = BoardColors(schematic: false)
    static let sheet = BoardColors(schematic: true)
    let schematic: Bool
    var profiles: BoardProfiles {
        didSet { if profiles != oldValue { profiles.write(schematic: schematic) } }
    }
    private init(schematic: Bool) {
        self.schematic = schematic
        profiles = BoardProfiles.read(schematic: schematic)
    }
    func colors(at index: Int? = nil, light: Bool) -> [UInt32] {
        profiles.colors(at: index, light: light, schematic: schematic)
    }

    static func color(_ value: UInt32) -> Color {
        Color(.sRGB, red: Double(value >> 16) / 255, green: Double(value >> 8 & 255) / 255,
              blue: Double(value & 255) / 255, opacity: 1)
    }
}

struct BoardSwatches: View {
    let colors: [UInt32]
    var schematic = false
    var body: some View {
        HStack(spacing: 4) {
            ForEach(schematic ? [14, 6, 17] : [12, 5, 16], id: \.self) { i in
                Rectangle().fill(BoardColors.color(colors[i])).frame(width: 10, height: 10)
            }
        }
        .padding(.horizontal, 9).padding(.vertical, 7)
        .background(BoardColors.color(colors[24]))
        .overlay(Rectangle().stroke(.secondary.opacity(0.35))).accessibilityHidden(true)
    }
}

struct BoardColorsView: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var scheme
    @State private var draft: [UInt32] = []
    @State private var name = ""
    @State private var invalid = false
    @State private var deleting = false
    var schematic = false
    private var store: BoardColors { schematic ? .sheet : .shared }
    private var presets: [String] { [
        Tr.k("board.colors.midnight"), Tr.k("board.colors.porcelain"), Tr.k("board.colors.classic"),
        Tr.k("board.colors.synthwave"), Tr.k("board.colors.toxic"), Tr.k("board.colors.flare"),
        Tr.k("board.colors.riso"), Tr.k("board.colors.blueprint")
    ] }
    private var names: [String] { presets + store.profiles.custom.map(\.name) }
    private var first: [Int] { schematic ? [24, 14, 17, 6, 2, 7, 5, 12] : [24, 12, 5, 13, 16, 3, 22, 23] }

    var body: some View {
        NavigationStack {
            Form {
                if draft.isEmpty { choices } else { editor }
            }
            .navigationTitle(Tr.k(schematic ? "schematic.colors.title" : "board.colors.title")).navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(draft.isEmpty ? Tr.k("common.close") : Tr.k("common.cancel")) {
                        if draft.isEmpty { dismiss() } else { draft = [] }
                    }
                }
                if !draft.isEmpty {
                    ToolbarItem(placement: .confirmationAction) {
                        Button(Tr.k("common.save")) {
                            if store.profiles.save(name: name, colors: draft, presets: presets) {
                                draft = []
                            } else { invalid = true }
                        }
                    }
                }
            }
        }
    }

    @ViewBuilder private var choices: some View {
        let current = store.profiles.selected
        Section {
            ForEach(names.indices, id: \.self) { i in
                Button { store.profiles.select(i) } label: {
                    HStack {
                        BoardSwatches(colors: store.colors(at: i, light: scheme == .light), schematic: schematic)
                        Text(names[i]).foregroundStyle(.primary)
                        Spacer()
                        if i == current { Image(systemName: "checkmark") }
                    }
                }
                .accessibilityAddTraits(i == current ? .isSelected : [])
            }
        }
        Section {
            if schematic {
                Toggle(Tr.k("schematic.colors.contrast"), isOn: Binding(
                    get: { store.profiles.preserveInk != true }, set: { store.profiles.preserveInk = !$0 }))
            }
            Button(Tr.k("board.colors.edit")) {
                invalid = false
                name = current >= BoardProfiles.builtins ? names[current] : ""
                draft = store.colors(light: scheme == .light)
            }
            if current >= BoardProfiles.builtins {
                Button(Tr.k("common.delete"), role: .destructive) { deleting = true }
                    .confirmationDialog(Tr.k("board.colors.remove"), isPresented: $deleting, titleVisibility: .visible) {
                        Button(Tr.k("common.delete"), role: .destructive) { store.profiles.remove() }
                    }
            }
        }
    }

    @ViewBuilder private var editor: some View {
        Section {
            HStack {
                BoardSwatches(colors: draft)
                TextField(Tr.k("board.colors.name"), text: $name)
            }
            if invalid { Text(Tr.k("board.colors.name.error")).foregroundStyle(.red) }
        }
        Section {
            ForEach(first, id: \.self) { i in picker(i) }
            DisclosureGroup(Tr.k("board.colors.other")) {
                ForEach((0..<24).filter { !first.contains($0) }, id: \.self) { i in picker(i) }
            }
        }
    }

    private func picker(_ i: Int) -> some View {
        let sheetLayers = Tr.k("schematic.colors.layers").components(separatedBy: "|")
        let label = i == 24 ? Tr.k("board.colors.canvas") :
            schematic && sheetLayers.indices.contains(i) ? sheetLayers[i] :
            i == 23 ? Tr.k("board.colors.via") : BoardProfiles.layers[i]
        return ColorPicker(selection: Binding(get: {
            BoardColors.color(draft.indices.contains(i) ? draft[i] : 0)
        }, set: { newColor in
            var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
            guard draft.indices.contains(i), UIColor(newColor).getRed(&r, green: &g, blue: &b, alpha: &a) else { return }
            func channel(_ x: CGFloat) -> UInt32 { UInt32((min(1, max(0, x)) * 255).rounded()) }
            draft[i] = (channel(r) << 16) | (channel(g) << 8) | channel(b)
        }), supportsOpacity: false) {
            HStack {
                Text(label)
                Spacer()
                Text(String(format: "#%06X", draft[i])).font(.footnote.monospaced()).foregroundStyle(.secondary)
            }
        }
    }
}
