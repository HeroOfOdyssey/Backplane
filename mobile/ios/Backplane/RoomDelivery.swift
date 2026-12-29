import Foundation
import Observation

/// A room owns the editor across navigation. Only the submitted snapshot is
/// reserved for delivery. No callback writes into the next draft.
@Observable final class RoomDelivery {
    struct Key: Hashable {
        let hub: String
        let room: String
    }
    struct Post {
        let id: String
        let text: String
        let images: [Data]
    }
    struct Attempt {
        let post: Post
        let token = UUID()
    }

    let key: Key
    private let save: (RoomDelivery) -> Void
    var draft: String {
        didSet { if draft != oldValue { save(self) } }
    }
    var images: [Data] = []
    private(set) var outstanding: Attempt?
    private var claimed: UUID?
    private(set) var failure: String?
    private(set) var revision = 0

    init(key: Key, draft: String = "", save: @escaping (RoomDelivery) -> Void = { _ in }) {
        self.key = key
        self.save = save
        self.draft = draft
    }

    /// Reserve synchronously, before creating a Task or letting a second tap in.
    func begin() -> Attempt? {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard outstanding == nil, !text.isEmpty || !images.isEmpty else { return nil }
        let attempt = Attempt(post: Post(id: UUID().uuidString, text: text, images: images))
        outstanding = attempt
        draft = ""
        images = []
        return attempt
    }

    func retry(_ token: UUID) -> Attempt? {
        guard failure != nil, let previous = outstanding, previous.token == token else { return nil }
        let attempt = Attempt(post: previous.post) // same clientId after a lost reply
        failure = nil
        outstanding = attempt
        return attempt
    }

    /// Only one task can start this request, even if the view was recreated.
    func claim(_ attempt: Attempt) -> Bool {
        guard failure == nil, outstanding?.token == attempt.token, claimed != attempt.token else { return false }
        claimed = attempt.token
        return true
    }

    func finish(_ attempt: Attempt, error: String? = nil) {
        guard failure == nil, outstanding?.token == attempt.token else { return }
        if let error { failure = error; return }
        outstanding = nil
        failure = nil
        revision += 1
    }

    /// A poll can see our persisted post before the send returns, even after
    /// a timeout. Never infer delivery from matching text or a different room.
    func received(_ id: String, in room: Key) {
        guard room == key, outstanding?.post.id == id else { return }
        outstanding = nil
        failure = nil
    }

    func discardFailed(_ token: UUID) {
        guard failure != nil, outstanding?.token == token else { return }
        outstanding = nil
        failure = nil
    }
}
