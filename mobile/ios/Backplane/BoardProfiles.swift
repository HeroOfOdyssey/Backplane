import Foundation

/// Board colors in plot layer order. The last entry is both the canvas and the drill fill.
struct BoardProfiles: Codable, Equatable {
    struct Custom: Codable, Equatable {
        let name: String
        let colors: [UInt32]
    }

    private static let key = "viewer.board.colors.v1"
    private static let midnight = "8FAFC6 69AAC8 98C9D8 8ED7F0 219AAA 168CB8 9975FF F57FB0 79DA9D DCB35F B993FF 44E1B9 FF8952 FFDA85 1CAC90 FBC7A2 F4F7E9 C8A8F4 BFDBF3 95ADC9 89C7ED FD7298 EEEE9B FFC461 091523".split(separator: " ").map { UInt32($0, radix: 16)! }
    private static let porcelain = "475963 566E88 728092 295578 145954 086AAF 7949C3 B83D7F 297447 99670E 854EBD 0D756C C54323 965011 198372 C48141 252841 7F4E8A 5B627B 4A6389 4B6C91 C82C72 473754 926012 F7F4EB".split(separator: " ").map { UInt32($0, radix: 16)! }
    static let layers = "B.Fab B.CrtYd B.Paste B.SilkS B.Mask B.Cu In6.Cu In5.Cu In4.Cu In3.Cu In2.Cu In1.Cu F.Cu *.Cu F.Mask F.Paste F.SilkS F.CrtYd F.Fab Dwgs.User Cmts.User Margin Edge.Cuts Vias".components(separatedBy: " ")
    private(set) var selected = 0
    private(set) var custom: [Custom] = []

    static func read(_ defaults: UserDefaults = .standard) -> Self {
        guard let data = defaults.data(forKey: key),
              let library = try? JSONDecoder().decode(Self.self, from: data),
              (0..<(3 + library.custom.count)).contains(library.selected),
              library.custom.allSatisfy({ !$0.name.isEmpty && valid($0.colors) }) else { return Self() }
        return library
    }

    private static func valid(_ colors: [UInt32]) -> Bool {
        colors.count == 25 && colors.allSatisfy { $0 <= 0xffffff }
    }

    func write(_ defaults: UserDefaults = .standard) {
        defaults.set(try? JSONEncoder().encode(self), forKey: Self.key)
    }

    func colors(at index: Int? = nil, light: Bool) -> [UInt32] {
        switch index ?? selected {
        case 0: return Self.midnight
        case 1: return Self.porcelain
        case 2: return light ? AeTheme.lightBoard : AeTheme.darkBoard
        case let i: return custom[i - 3].colors
        }
    }

    mutating func select(_ index: Int) {
        guard (0..<(3 + custom.count)).contains(index) else { return }
        selected = index
    }

    mutating func save(name: String, colors: [UInt32], presets: [String]) -> Bool {
        let label = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard (1...40).contains(label.count), Self.valid(colors),
              !presets.contains(where: { $0.lowercased() == label.lowercased() }) else { return false }
        let profile = Custom(name: label, colors: colors)
        if selected >= 3 && custom[selected - 3].name == label {
            custom[selected - 3] = profile
        } else {
            guard !custom.contains(where: { $0.name.lowercased() == label.lowercased() }) else { return false }
            selected = 3 + custom.count
            custom.append(profile)
        }
        return true
    }

    mutating func remove() {
        guard selected >= 3 else { return }
        custom.remove(at: selected - 3)
        selected = 0
    }
}
