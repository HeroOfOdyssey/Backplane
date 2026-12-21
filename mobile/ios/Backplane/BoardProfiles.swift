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
    private static let vivid: [[UInt32]] = [
        "9983FB 9258FF 97B9FF 3EE4FF 4772F9 6636DF BCFF39 FFCC4D 18CEFF FF7054 4044DD 552096 FF319C 47FFF3 00DCA9 F5A7E0 FFF6FD F9ADFF DFD5FF 82B3FF 98DDFC FF6262 FFDF54 FFA7D9 100827",
        "4CBA90 36DB8D 72D3BA 80FAFF 2BDA54 008D68 9254EE FF9066 A8CEFF FF34B3 00666F 004F3B C5FF00 FF58BB 82ED5B BEEAB4 F4FFF1 85FCCC F3FA95 A2CFCE 74C4FF FF544E E3FF88 FFB43D 030F10",
        "F08789 E24F71 FF877B FFC49E 9D3056 E73432 FF71E7 D087FF 2DFFC0 FFB062 DE3063 B92217 FFE11C 62F2FF F55379 F8CCA1 FFF8E2 FFB489 FDD4C6 FFCB77 62D9FF FF247F FFE564 FFC170 21091E",
        "505489 7356BF B85D6E 632080 198D6D FF5272 2B9C4F 9A5317 6727BB E74600 F4624C FFA89C 1430DE 00705F 00A875 6344DD 201440 564251 2A2766 806393 00658F EB2828 271C85 00E1C6 FFF1CF",
        "86AAFF 86B3EF A8E7FF 6BE4FF 00DFB5 00A6FA 00FFCF DE90FF FF4567 FF963A 1885FB 0439A0 FFFFFF FFF347 08FFD5 FFA5CC 7FFFF2 80CCFF A3E2FF DDDCFF 89FADC FF645B B4FFEA FFC366 071A55",
    ].map { row in row.split(separator: " ").map { UInt32($0, radix: 16)! } }
    static let builtins = 3 + vivid.count
    private var presetCount: Int? = Self.builtins
    static let classic = 2
    private(set) var selected = Self.classic
    private(set) var custom: [Custom] = []

    static func read(_ defaults: UserDefaults = .standard) -> Self {
        guard let data = defaults.data(forKey: key),
              var library = try? JSONDecoder().decode(Self.self, from: data),
              library.custom.allSatisfy({ !$0.name.isEmpty && valid($0.colors) }) else { return Self() }
        // The previous format stored user profiles immediately after the first three presets.
        let count = library.presetCount ?? 3
        guard (3...builtins).contains(count), (0..<(count + library.custom.count)).contains(library.selected) else { return Self() }
        if library.selected >= count { library.selected += builtins - count }
        library.presetCount = builtins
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
        case Self.classic: return light ? AeTheme.lightBoard : AeTheme.darkBoard
        case let i where i < Self.builtins: return Self.vivid[i - 3]
        case let i: return custom[i - Self.builtins].colors
        }
    }

    mutating func select(_ index: Int) {
        guard (0..<(Self.builtins + custom.count)).contains(index) else { return }
        selected = index
    }

    mutating func save(name: String, colors: [UInt32], presets: [String]) -> Bool {
        let label = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard (1...40).contains(label.count), Self.valid(colors),
              !presets.contains(where: { $0.lowercased() == label.lowercased() }) else { return false }
        let profile = Custom(name: label, colors: colors)
        if selected >= Self.builtins && custom[selected - Self.builtins].name == label {
            custom[selected - Self.builtins] = profile
        } else {
            guard !custom.contains(where: { $0.name.lowercased() == label.lowercased() }) else { return false }
            selected = Self.builtins + custom.count
            custom.append(profile)
        }
        return true
    }

    mutating func remove() {
        guard selected >= Self.builtins else { return }
        custom.remove(at: selected - Self.builtins)
        selected = Self.classic
    }
}
