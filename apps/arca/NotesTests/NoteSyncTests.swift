import XCTest

/// A stand-in for the Mac's `/v3/notes/sync` (desktop_chat/notes.rs `sync_notes`), with the
/// same rules: writes name the text they were based on, a stale write gets `conflict`.
@MainActor
private final class FakeMac {
    struct Note { var markdown: String; var updatedAt: Int64; var kind: String? = nil }
    var notes: [String: Note] = [:]
    var now: Int64 = 10_000
    var calls: [String] = []
    var offline = false

    func exchange(_ body: [String: Any]) async throws -> [String: Any] {
        if offline { throw URLError(.notConnectedToInternet) }
        let op = body["op"] as! String
        calls.append(op)
        switch op {
        case "list":
            return ["rows": notes.keys.sorted().map { row($0) }]
        case "get":
            let id = body["id"] as! String
            guard notes[id] != nil else { return ["id": id, "missing": true] }
            return full(id)
        case "put":
            let id = body["id"] as! String
            let markdown = body["markdown"] as! String
            let base = body["base"] as? String
            if let current = notes[id] {
                if NoteHash.of(current.markdown) == NoteHash.of(markdown) { return ["saved": row(id)] }
                if base != NoteHash.of(current.markdown) { return ["conflict": true, "note": full(id)] }
            }
            let at = (body["updatedAt"] as? Int64).map { min($0, now) } ?? now
            notes[id] = Note(markdown: markdown, updatedAt: at)
            return ["saved": row(id)]
        case "delete":
            let id = body["id"] as! String
            guard let current = notes[id] else { return ["deleted": true] }
            if NoteHash.of(current.markdown) != body["base"] as? String { return ["conflict": true, "note": full(id)] }
            notes[id] = nil
            return ["deleted": true]
        default:
            XCTFail("unknown op \(op)")
            return [:]
        }
    }

    private func row(_ id: String) -> [String: Any] {
        let n = notes[id]!
        return ["id": id, "hash": NoteHash.of(n.markdown), "updatedAt": NSNumber(value: n.updatedAt),
                "kind": n.kind as Any? ?? NSNull(), "tags": ["t"]]
    }

    private func full(_ id: String) -> [String: Any] {
        var r = row(id)
        r["markdown"] = notes[id]!.markdown
        return r
    }
}

@MainActor
final class NoteSyncTests: XCTestCase {
    private var clock: Int64 = 1_000
    private func store() -> NoteStore {
        let s = NoteStore(fileURL: nil)
        s.now = { [unowned self] in clock }
        return s
    }
    private func sync(_ s: NoteStore, _ mac: FakeMac) async throws {
        try await NoteSync.run(store: s) { try await mac.exchange($0) }
    }

    func testAPhoneNoteGoesUpAndAMacNoteComesDown() async throws {
        let phone = store()
        let mac = FakeMac()
        let id = phone.create()
        phone.update(id, markdown: "# 장보기\n- [ ] 우유")
        mac.notes["m1"] = .init(markdown: "Mac idea", updatedAt: 500, kind: "idea")
        try await sync(phone, mac)
        XCTAssertEqual(mac.notes[id]?.markdown, "# 장보기\n- [ ] 우유")
        XCTAssertEqual(phone.raw(id)?.dirty, false)
        XCTAssertEqual(phone.raw(id)?.base, NoteHash.of("# 장보기\n- [ ] 우유"))
        XCTAssertEqual(phone.note("m1")?.markdown, "Mac idea")
        XCTAssertEqual(phone.note("m1")?.kind, "idea", "the sorter's chip comes along")

        mac.calls = []
        try await sync(phone, mac)
        XCTAssertEqual(mac.calls, ["list"], "an unchanged library costs one list")
    }

    func testEditsQueueWhileTheMacIsAwayAndGoUpLater() async throws {
        let phone = store()
        let mac = FakeMac()
        mac.offline = true
        let id = phone.create()
        phone.update(id, markdown: "written on the subway")
        do { try await sync(phone, mac); XCTFail("offline should throw") } catch {}
        XCTAssertEqual(phone.raw(id)?.dirty, true, "still queued")
        XCTAssertEqual(phone.note(id)?.markdown, "written on the subway", "and still readable")
        mac.offline = false
        try await sync(phone, mac)
        XCTAssertEqual(mac.notes[id]?.markdown, "written on the subway")
    }

    func testBothChangedTheLaterEditKeepsTheNoteAndTheOtherBecomesACopy() async throws {
        let phone = store()
        let mac = FakeMac()
        mac.notes["n"] = .init(markdown: "base", updatedAt: 100)
        try await sync(phone, mac)
        // The Mac edits at 2_000; the phone edits later, at 3_000.
        mac.notes["n"] = .init(markdown: "base + mac", updatedAt: 2_000)
        clock = 3_000
        phone.update("n", markdown: "base + phone")
        try await sync(phone, mac)
        XCTAssertEqual(mac.notes["n"]?.markdown, "base + phone", "the later edit wins the note")
        let copies = mac.notes.values.filter { $0.markdown.contains("base + mac") }
        XCTAssertEqual(copies.count, 1, "the Mac's text survives as a copy")
        XCTAssertNotEqual(NoteMarkdown.title(copies[0].markdown), "base + mac", "and is marked as one")
        XCTAssertEqual(phone.visible.count, 2)
    }

    func testBothChangedAndTheMacIsLaterThePhoneTextBecomesACopy() async throws {
        let phone = store()
        let mac = FakeMac()
        mac.notes["n"] = .init(markdown: "base", updatedAt: 100)
        try await sync(phone, mac)
        clock = 2_000
        phone.update("n", markdown: "base + phone")
        mac.notes["n"] = .init(markdown: "base + mac", updatedAt: 5_000)
        try await sync(phone, mac)
        XCTAssertEqual(phone.note("n")?.markdown, "base + mac")
        XCTAssertEqual(phone.raw("n")?.dirty, false)
        let copy = phone.visible.first { $0.id != "n" }
        XCTAssertTrue(copy?.markdown.contains("base + phone") == true, "the phone's words are never dropped")
        XCTAssertEqual(copy?.dirty, false, "and went up in the same pass")
        XCTAssertEqual(mac.notes.count, 2)
    }

    func testAnOpenNoteIsNeverRewrittenUnderTheCursor() async throws {
        let phone = store()
        let mac = FakeMac()
        mac.notes["n"] = .init(markdown: "v1", updatedAt: 100)
        try await sync(phone, mac)
        phone.editing.insert("n")
        mac.notes["n"] = .init(markdown: "v2 from mac", updatedAt: 200)
        try await sync(phone, mac)
        XCTAssertEqual(phone.note("n")?.markdown, "v1", "pull waits while the note is open")
        phone.editing.remove("n")
        try await sync(phone, mac)
        XCTAssertEqual(phone.note("n")?.markdown, "v2 from mac")
    }

    func testDeletesTravelBothWaysButAChangedNoteSurvives() async throws {
        let phone = store()
        let mac = FakeMac()
        mac.notes["a"] = .init(markdown: "a", updatedAt: 1)
        mac.notes["b"] = .init(markdown: "b", updatedAt: 1)
        try await sync(phone, mac)
        phone.delete("a")
        mac.notes["b"] = nil
        try await sync(phone, mac)
        XCTAssertNil(mac.notes["a"])
        XCTAssertNil(phone.raw("b"), "deleted on the Mac, gone here")
        // Deleted on the phone while the Mac changed it: the Mac's text comes back.
        mac.notes["c"] = .init(markdown: "c", updatedAt: 1)
        try await sync(phone, mac)
        phone.delete("c")
        mac.notes["c"] = .init(markdown: "c changed", updatedAt: 2)
        try await sync(phone, mac)
        XCTAssertEqual(phone.note("c")?.markdown, "c changed")
        XCTAssertNotNil(mac.notes["c"])
    }

    func testBlankNotesAreNeverKeptOrSent() async throws {
        let phone = store()
        let mac = FakeMac()
        let id = phone.create()
        phone.discardIfBlank(id)
        XCTAssertNil(phone.raw(id))
        let other = phone.create()
        phone.update(other, markdown: "- [ ] ")
        try await sync(phone, mac)
        XCTAssertTrue(mac.notes.isEmpty)
    }

    func testAutosaveWritesOnceAfterAPauseAndFlushesOnLeave() async throws {
        var saved: [String] = []
        let autosave = NoteAutosave(pause: .milliseconds(80)) { saved.append($0) }
        autosave.change("a")
        autosave.change("ab")
        autosave.change("abc")
        XCTAssertTrue(saved.isEmpty, "nothing while typing")
        try await Task.sleep(for: .milliseconds(250))
        XCTAssertEqual(saved, ["abc"], "one save per pause, the latest text")
        autosave.change("abcd")
        autosave.flush()
        XCTAssertEqual(saved, ["abc", "abcd"], "leaving saves at once")
        try await Task.sleep(for: .milliseconds(150))
        XCTAssertEqual(saved.count, 2, "and not twice")
    }

    func testTheStoreSurvivesARelaunch() throws {
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("notes-\(UUID()).json")
        defer { try? FileManager.default.removeItem(at: url) }
        let first = NoteStore(fileURL: url)
        let id = first.create()
        first.update(id, markdown: "kept")
        let second = NoteStore(fileURL: url)
        XCTAssertEqual(second.note(id)?.markdown, "kept")
        XCTAssertEqual(second.raw(id)?.dirty, true, "and still queued for the Mac")
    }

    func testLaunchFallsBackToTheMainChatWhenTheSavedOneIsGone() {
        XCTAssertEqual(PhoneLastSpot.chatToOpen(saved: nil, main: "main", exists: { _ in true }), "main")
        XCTAssertEqual(PhoneLastSpot.chatToOpen(saved: "gone", main: "main", exists: { _ in false }), "main")
        XCTAssertEqual(PhoneLastSpot.chatToOpen(saved: "x", main: "main", exists: { $0 == "x" }), "x")
        XCTAssertTrue(PhoneLastSpot.isMacMainTitle("메인 관제"))
        XCTAssertTrue(PhoneLastSpot.isMacMainTitle("Main control (Mac)"))
        XCTAssertFalse(PhoneLastSpot.isMacMainTitle("Maintenance"))
    }

    func testTheLastSpotRoundTripsPerAccount() {
        let defaults = UserDefaults(suiteName: "notes-tests-\(UUID())")!
        XCTAssertNil(PhoneLastSpot.load(defaults: defaults), "nothing saved means first launch")
        PhoneLastSpot.update(defaults: defaults) { $0.tab = "memory"; $0.note = "n1" }
        XCTAssertEqual(PhoneLastSpot.load(defaults: defaults), PhoneLastSpot(tab: "memory", note: "n1"))
    }
}
