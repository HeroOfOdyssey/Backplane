import Foundation

let suite = "BoardProfilesTests." + UUID().uuidString
let defaults = UserDefaults(suiteName: suite)!
defer { defaults.removePersistentDomain(forName: suite) }
var profiles = BoardProfiles.read(defaults)
let names = ["Midnight", "Porcelain", "Classic"]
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
profiles.select(3)
precondition(profiles.colors(light: false) == draft)
profiles.remove()
precondition(profiles.selected == 0 && profiles.custom.isEmpty)
defaults.set(Data("{}".utf8), forKey: "viewer.board.colors.v1")
precondition(BoardProfiles.read(defaults) == BoardProfiles())
