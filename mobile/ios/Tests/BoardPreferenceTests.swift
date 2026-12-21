import Foundation

let suite = "BoardPreferenceTests." + UUID().uuidString
let store = UserDefaults(suiteName: suite)!
defer { store.removePersistentDomain(forName: suite) }
let root = "main.kicad_pcb", alt = "boards/twin/main.kicad_pcb"
let renamed = "boards/new/main.kicad_pcb"
let boards = [root, alt]
let scope = BoardPreference(hub: "a", project: "b", thread: "c")
scope.pick(alt, available: boards, defaults: store)
let reopened = BoardPreference(hub: "a", project: "b", thread: "c")
let selection = reopened.saved(in: boards.reversed(), defaults: UserDefaults(suiteName: suite)!)
precondition(selection == alt)
for other in [BoardPreference(hub: "other", project: "b", thread: "c"),
              BoardPreference(hub: "a", project: "other", thread: "c"),
              BoardPreference(hub: "a", project: "b", thread: "other"),
              BoardPreference(hub: "", project: "b", thread: "c")] {
    precondition(other.saved(in: boards, defaults: store).isEmpty)
}
precondition(BoardPreference.resolve(boards, explicit: root, saved: selection, active: alt, projectDefault: alt) == root)
precondition(BoardPreference.resolve(boards, explicit: "", saved: selection, active: root, projectDefault: root) == alt)
precondition(BoardPreference.resolve([root, renamed], explicit: "", saved: selection, active: renamed, projectDefault: root) == renamed)
precondition(BoardPreference.resolve([renamed, root], explicit: "", saved: selection, active: alt, projectDefault: root) == root)
precondition(BoardPreference.resolve([renamed], explicit: "", saved: selection, active: alt, projectDefault: root) == renamed)
precondition(BoardPreference.resolve([], explicit: root, saved: selection, active: alt, projectDefault: root) == nil)
precondition(scope.saved(in: [renamed, root], defaults: store).isEmpty)
scope.pick(root, available: [], defaults: store)
precondition(scope.saved(in: boards, defaults: store) == alt)
scope.pick(root, available: boards, defaults: store)
precondition(scope.saved(in: boards, defaults: store) == root)
print("Board preferences passed")
