import Foundation

func check(_ ok: Bool, _ reason: String) {
    if !ok { fatalError(reason) }
}

let key = RoomDelivery.Key(hub: "one", room: "room")
let otherHub = RoomDelivery.Key(hub: "two", room: "room")
let otherRoom = RoomDelivery.Key(hub: "one", room: "another")
var storage = [key: "restored"]
let editor = RoomDelivery(key: key, draft: storage[key] ?? "") { storage[$0.key] = $0.draft }
check(editor.draft == "restored", "draft restored")
check(storage[otherRoom] == nil && storage[otherHub] == nil, "separate draft slots")
editor.draft = "  "
check(editor.begin() == nil, "whitespace alone is not a post")
editor.draft = " first "
editor.images = [Data([1])]
let first = editor.begin()!
check(editor.claim(first) && !editor.claim(first), "one request per attempt")
check(first.post.text == "first" && first.post.images == [Data([1])], "snapshot")
check(editor.draft.isEmpty && editor.images.isEmpty, "ready to type immediately")
check(storage[key] == "", "submitted text no longer appears as an unsent draft")
editor.draft = "second"
editor.images = [Data([2])]
check(editor.begin() == nil && editor.retry(first.token) == nil, "double tap during send")
editor.discardFailed(first.token)
check(editor.outstanding?.token == first.token, "cannot discard a delivery in progress")
editor.finish(first, error: "timeout")
check(editor.failure == "timeout" && editor.begin() == nil, "visible error keeps the post reserved")
check(editor.draft == "second" && editor.images == [Data([2])], "failure preserves next draft")
let retry = editor.retry(first.token)!
check(!editor.claim(first) && editor.claim(retry) && !editor.claim(retry), "only a fresh retry can send")
check(retry.token != first.token && retry.post.id == first.post.id, "fresh attempt, same clientId")
check(retry.post.text == "first" && retry.post.images == [Data([1])], "retry sends original snapshot")
check(editor.retry(first.token) == nil, "double retry")
editor.finish(first)
editor.finish(first, error: "late")
check(editor.outstanding?.token == retry.token && editor.failure == nil, "old callbacks ignored")
editor.received(first.post.id, in: otherHub)
editor.received(first.post.id, in: otherRoom)
editor.received("first", in: key)
check(editor.outstanding?.token == retry.token, "never match text, another room or another hub")
editor.received(first.post.id, in: key)
check(editor.outstanding == nil && editor.revision == 0, "matching poll beats reply without another poll")
let second = editor.begin()!
check(editor.claim(second), "new post can proceed after poll")
editor.finish(retry, error: "late")
editor.received(first.post.id, in: key)
check(second.post.id != first.post.id && editor.outstanding?.token == second.token, "old result cannot unlock new post")
editor.draft = "second"
editor.images = [Data([2])]
editor.finish(second)
editor.finish(second)
check(editor.revision == 1 && editor.outstanding == nil, "one refresh per acknowledgement")
check(editor.draft == "second" && editor.images == [Data([2])], "even an identical next draft survives")
check(storage[key] == "second", "late acknowledgement cannot clear persisted draft")

editor.draft = ""
let photo = editor.begin()!
check(editor.claim(photo), "photo attempt")
check(photo.post.images == [Data([2])] && photo.post.text.isEmpty, "photo-only post")
editor.finish(photo, error: "offline")
editor.draft = "keep"
editor.discardFailed(first.token)
check(editor.retry(first.token) == nil && editor.failure == "offline", "stale buttons ignored")
editor.discardFailed(photo.token)
check(editor.draft == "keep" && editor.outstanding == nil && editor.failure == nil, "discard only failed snapshot")
let lost = editor.begin()!
check(editor.claim(lost), "last attempt")
editor.finish(lost, error: "lost reply")
editor.received(lost.post.id, in: key)
check(editor.retry(lost.token) == nil && editor.failure == nil, "persisted post reconciles a timeout")
print("Room delivery checks passed")
