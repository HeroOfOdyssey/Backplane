import Foundation

/// Viewer colors in plot order. Entry 24 is the canvas, also used for board drills.
struct BoardProfiles: Codable, Equatable {
    struct Custom: Codable, Equatable {
        let name: String
        let colors: [UInt32]
    }

    private static func key(_ schematic: Bool) -> String {
        schematic ? "viewer.schematic.colors.v1" : "viewer.board.colors.v1"
    }
    var preserveInk: Bool?
    private static let sheet: [[UInt32]] = [
        "6587A7 11283C 162F43 83BFF7 799BBF BDD4EA FFAD75 FF9863 96D5FF FFD895 F0F6FF ADC1D5 B69CFF B69CFF 4AE8C4 9CAABF 4AE8C4 F0F6FF 7EC8FF FFDA85 94C6FF BDD4EA FFDA85 FF607D 091523",
        "697A8A E8EBE8 FFF0D5 386999 596E86 445875 B44B2F 98341C 235788 805218 20334C 51616E 733DA7 733DA7 007565 546674 007565 172E44 005BA3 905107 214A82 425873 905107 BE143A F7F4EB",
        "9074E1 221642 32174B BC99FF B69BFC F7C6FF FF55B6 FF91CC 69EEFA F9E197 FFF1FC C7C3FD C49BFF BAACFF 42F6FC C3A1FF 42F6FC EEFBFF E1FF72 FFCA65 59F4FF D3BEFF FFCA65 FF565C 100827",
        "598F85 0F2524 142A23 6CEEC4 75B69F A2D8C1 C5FF00 D2F83F 94F2FF FFE493 F3FFF8 B8DCC4 FF70BE FF70BE 40F8B8 A0B4B0 40F8B8 ECFFF6 7DDFFF FFF447 C5FF00 71DFD9 FFF447 FF5C69 030F10",
        "C1769A 371327 431D30 FF9769 CE83A5 FFC2AD FFE11C FF9B44 FED9C7 FFAC5D FFF9DB F2BBCA A69AFF A69AFF 69F1FF BF92BB 69F1FF FFF5E4 FF88E2 FFE16A FF9268 FFB4A3 FFE16A FF405C 21091E",
        "85578A F5E2BD FFE6B1 793781 8D3661 673974 CF2348 B51C43 203095 8A4222 201440 514570 803AA4 803AA4 1430DE 945044 1430DE 251846 006A55 A73310 1F3D9C 623D60 A73310 BD133B FFF1CF",
        "7498ED 102C6C 153470 6CCCFF 92BBF9 BCE1FF FFFFFF C4F2FF 8CD9FF FFF77B F2FCFF BBD5FF D7AAFF D7AAFF 51FFDE A1C2F5 51FFDE FFFFFF FFF347 B1DFFF 8FF7FF D0DEFF B1DFFF FF7898 071A55",
    ].map { row in row.split(separator: " ").map { UInt32($0, radix: 16)! } }

    static func readable(_ rgb: UInt32, on bg: UInt32) -> UInt32 {
        func brightness(_ c: UInt32) -> Double {
            let sum = (c >> 16) * 299 + ((c >> 8) & 255) * 587 + (c & 255) * 114
            return Double(sum) / 1000
        }
        let ink = brightness(rgb), paper = brightness(bg)
        if abs(ink - paper) >= 110 { return rgb }
        let end = paper < 128 ? 255.0 : 0.0
        let blend = (paper + (paper < 128 ? 110 : -110) - ink) / (end - ink)
        func channel(_ v: UInt32) -> UInt32 {
            UInt32((Double(v) + (end - Double(v)) * blend).rounded())
        }
        return (channel(rgb >> 16) << 16) | (channel((rgb >> 8) & 255) << 8) | channel(rgb & 255)
    }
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
    private(set) var selected = 0
    private(set) var custom: [Custom] = []

    static func read(_ defaults: UserDefaults = .standard, schematic: Bool = false) -> Self {
        guard let data = defaults.data(forKey: key(schematic)),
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

    func write(_ defaults: UserDefaults = .standard, schematic: Bool = false) {
        defaults.set(try? JSONEncoder().encode(self), forKey: Self.key(schematic))
    }

    func colors(at index: Int? = nil, light: Bool, schematic: Bool = false) -> [UInt32] {
        let choice = index ?? selected
        if schematic && choice < Self.builtins {
            if choice == 2 {
                return AeTheme.look(light: light, open: "schematic") + [AeTheme.background(light: light, open: "schematic")]
            }
            return Self.sheet[choice < 2 ? choice : choice - 1]
        }
        switch index ?? selected {
        case 0: return Self.midnight
        case 1: return Self.porcelain
        case 2: return light ? AeTheme.lightBoard : AeTheme.darkBoard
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
        selected = 0
    }
}
