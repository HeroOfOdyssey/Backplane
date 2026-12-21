import Foundation

let suite = "BoardProfilesTests." + UUID().uuidString
let defaults = UserDefaults(suiteName: suite)!
defer { defaults.removePersistentDomain(forName: suite) }
var profiles = BoardProfiles.read(defaults)
let names = ["Midnight", "Porcelain", "Classic", "Synthwave", "Toxic", "Solar Flare", "Risograph", "Blueprint"]
precondition(names.count == BoardProfiles.builtins)
for i in 3..<names.count {
    profiles.select(i)
    profiles.write(defaults)
    let restored = BoardProfiles.read(defaults)
    precondition(restored.selected == i && restored.colors(light: false).count == 25)
    precondition(restored.colors(light: true) == profiles.colors(light: false))
}
profiles.select(0)
precondition(profiles.colors(light: true)[24] == 0x091523)
precondition(profiles.colors(at: 1, light: false)[5] == 0x086aaf)
precondition(profiles.colors(at: 2, light: false) == AeTheme.darkBoard)
precondition(profiles.colors(at: 2, light: true) == AeTheme.lightBoard)
var draft = profiles.colors(light: false)
draft[12] = 0xabcdef
precondition(!profiles.save(name: " classic ", colors: draft, presets: names))
precondition(!profiles.save(name: "Bad", colors: [0], presets: names))
precondition(profiles.save(name: " Mine ", colors: draft, presets: names))
profiles.write(defaults)
profiles = BoardProfiles.read(defaults)
precondition(profiles.colors(light: true) == draft)
draft[5] = 0x123456
precondition(profiles.save(name: "Mine", colors: draft, presets: names))
precondition(profiles.custom.count == 1)
profiles.select(0)
precondition(!profiles.save(name: "Mine", colors: draft, presets: names))
profiles.select(BoardProfiles.builtins)
precondition(profiles.colors(light: false) == draft)
let old: [String: Any] = ["selected": 3, "custom": [["name": "Mine", "colors": draft]]]
defaults.set(try! JSONSerialization.data(withJSONObject: old), forKey: "viewer.board.colors.v1")
precondition(BoardProfiles.read(defaults) == profiles)
profiles.remove()
precondition(profiles.selected == 0 && profiles.custom.isEmpty)
defaults.set(Data("{}".utf8), forKey: "viewer.board.colors.v1")
precondition(BoardProfiles.read(defaults) == BoardProfiles())

var sheet = BoardProfiles.read(defaults, schematic: true)
for i in names.indices {
    precondition(sheet.colors(at: i, light: false, schematic: true).count == 25)
}
precondition(sheet.colors(light: true, schematic: true)[14] == 0x4ae8c4)
precondition(sheet.colors(at: 2, light: true, schematic: true)[24] == AeTheme.lightSchBg)
precondition(BoardProfiles.readable(0x143956, on: 0x091523) != 0x143956)
precondition(BoardProfiles.readable(0xffffff, on: 0x091523) == 0xffffff)
sheet.preserveInk = true
precondition(sheet.save(name: "My sheet", colors: draft, presets: names))
sheet.write(defaults, schematic: true)
precondition(BoardProfiles.read(defaults, schematic: true) == sheet)
precondition(BoardProfiles.read(defaults).custom.isEmpty)
