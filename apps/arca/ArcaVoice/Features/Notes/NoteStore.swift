import CryptoKit
import Foundation
import Observation

/// One note on this phone. The text is the whole markdown; the title is its first line.
struct PhoneNote: Codable, Identifiable, Equatable {
    var id: String
    var markdown: String
    var createdAt: Int64
    var updatedAt: Int64
    /// Hash of the Mac's text this copy last matched; nil until the Mac has seen the note.
    var base: String?
    /// Edited (or deleted) here since the Mac last saw it.
    var dirty = false
    /// Deleted here, waiting for the Mac to hear about it.
    var deleted = false
    /// What Arca's sorter on the Mac said, for the list chips.
    var kind: String?
    var tags: [String] = []
    /// Too big for the phone link (pasted images): only the Mac has the text.
    var tooLarge = false

    var title: String { NoteMarkdown.title(markdown) }
    var preview: String { NoteMarkdown.preview(markdown) }
}

enum NoteHash {
    /// SHA-256 hex of the text, the same digest the Mac's `/v3/notes/sync` compares.
    static func of(_ markdown: String) -> String {
        SHA256.hash(data: Data(markdown.utf8)).map { String(format: "%02x", $0) }.joined()
    }
}

/// The phone's notes, kept in one JSON file so writing works with no network and no Mac.
@MainActor @Observable
final class NoteStore {
    private(set) var notes: [PhoneNote] = []
    @ObservationIgnored private let fileURL: URL?
    @ObservationIgnored var now: () -> Int64 = { Int64(Date().timeIntervalSince1970 * 1000) }
    /// Called after a local edit lands, so sync can push it soon.
    @ObservationIgnored var onLocalChange: (() -> Void)?
    /// Notes open in the editor. Sync never changes their text under the person's fingers:
    /// the Mac's version waits, or becomes a conflict copy.
    @ObservationIgnored var editing: Set<String> = []

    init(fileURL: URL?) {
        self.fileURL = fileURL
        if let fileURL, let data = try? Data(contentsOf: fileURL) {
            if let decoded = try? JSONDecoder().decode([PhoneNote].self, from: data) {
                notes = decoded
            } else {
                // Keep the unreadable file for a human; start fresh beside it.
                let aside = fileURL.deletingPathExtension()
                    .appendingPathExtension("unreadable-\(Int(Date().timeIntervalSince1970)).json")
                try? FileManager.default.copyItem(at: fileURL, to: aside)
            }
        }
    }

    /// Notes to show, last edited first.
    var visible: [PhoneNote] {
        notes.filter { !$0.deleted }.sorted { $0.updatedAt > $1.updatedAt }
    }

    func note(_ id: String) -> PhoneNote? { notes.first { $0.id == id && !$0.deleted } }

    func search(_ query: String) -> [PhoneNote] {
        let q = query.trimmingCharacters(in: .whitespaces)
        guard !q.isEmpty else { return visible }
        return visible.filter {
            $0.markdown.localizedCaseInsensitiveContains(q) || $0.tags.contains { $0.localizedCaseInsensitiveContains(q) }
        }
    }

    /// A blank note to type into. It is only kept once it says something (`discardIfBlank`).
    @discardableResult
    func create(markdown: String = "") -> String {
        let at = now()
        let id = UUID().uuidString.lowercased()
        notes.append(PhoneNote(id: id, markdown: markdown, createdAt: at, updatedAt: at, dirty: true))
        persist()
        return id
    }

    /// Autosave from the editor. Unchanged text is a no-op.
    func update(_ id: String, markdown: String) {
        guard let i = notes.firstIndex(where: { $0.id == id }), notes[i].markdown != markdown, !notes[i].tooLarge else { return }
        notes[i].markdown = markdown
        notes[i].updatedAt = now()
        notes[i].dirty = true
        notes[i].deleted = false
        persist()
        onLocalChange?()
    }

    func delete(_ id: String) {
        guard let i = notes.firstIndex(where: { $0.id == id }) else { return }
        if notes[i].base == nil {
            notes.remove(at: i)   // The Mac never saw it.
        } else {
            notes[i].deleted = true
            notes[i].dirty = true
            notes[i].updatedAt = now()
        }
        persist()
        onLocalChange?()
    }

    /// Leaving a note that never said anything: it is not kept.
    func discardIfBlank(_ id: String) {
        guard let n = note(id), NoteMarkdown.isBlank(n.markdown) else { return }
        delete(id)
    }

    // MARK: - Sync bookkeeping (NoteSync)

    func replace(_ note: PhoneNote) {
        if let i = notes.firstIndex(where: { $0.id == note.id }) {
            guard notes[i] != note else { return }
            notes[i] = note
        } else { notes.append(note) }
        persist()
    }

    func remove(_ id: String) {
        notes.removeAll { $0.id == id }
        persist()
    }

    func raw(_ id: String) -> PhoneNote? { notes.first { $0.id == id } }

    private func persist() {
        guard let fileURL else { return }
        do {
            try FileManager.default.createDirectory(at: fileURL.deletingLastPathComponent(), withIntermediateDirectories: true)
            try JSONEncoder().encode(notes).write(to: fileURL, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        } catch {
            NSLog("[Arca notes] write failed: %@", "\(error)")
        }
    }
}

/// Saves the open note on every pause in typing, with no save button. `flush` saves what is
/// pending at once (leaving the note, the app going to the background).
@MainActor
final class NoteAutosave {
    private let pause: Duration
    private let save: (String) -> Void
    private var pending: String?
    private var timer: Task<Void, Never>?

    init(pause: Duration = .milliseconds(600), save: @escaping (String) -> Void) {
        self.pause = pause
        self.save = save
    }

    func change(_ text: String) {
        pending = text
        timer?.cancel()
        timer = Task { [weak self, pause] in
            try? await Task.sleep(for: pause)
            guard !Task.isCancelled else { return }
            self?.flush()
        }
    }

    func flush() {
        timer?.cancel()
        timer = nil
        guard let text = pending else { return }
        pending = nil
        save(text)
    }
}

/// Trades notes with the Mac's `/v3/notes/sync` over the phone link (`librarySync`, collection
/// `notes`). Local edits go first, each naming the Mac text it was based on; then the Mac's list
/// comes back and anything new or changed there is fetched.
///
/// Conflict rule: when both sides changed a note since they last agreed, the later edit
/// (`updatedAt`) keeps the note and the other text is saved as a separate "(충돌 사본)" note.
/// No text is ever dropped silently.
@MainActor
enum NoteSync {
    enum SyncError: Error { case invalidReply }
    typealias Exchange = @MainActor ([String: Any]) async throws -> [String: Any]

    static func run(store: NoteStore, exchange: Exchange) async throws {
        try await push(store: store, exchange: exchange)
        try await pull(store: store, exchange: exchange)
        // Conflict copies made above go up in the same pass.
        if store.notes.contains(where: \.dirty) { try await push(store: store, exchange: exchange) }
    }

    private static func push(store: NoteStore, exchange: Exchange) async throws {
        for id in store.notes.filter(\.dirty).map(\.id) {
            try Task.checkCancellation()
            guard let local = store.raw(id), local.dirty, !local.tooLarge else { continue }
            if local.deleted {
                guard let base = local.base else { store.remove(id); continue }
                let reply = try await exchange(["op": "delete", "id": id, "base": base])
                if reply["deleted"] as? Bool == true {
                    if store.raw(id)?.deleted == true { store.remove(id) }
                } else if reply["conflict"] as? Bool == true, let mac = reply["note"] as? [String: Any] {
                    // The Mac changed it after we deleted: its text comes back rather than vanishing.
                    if var current = store.raw(id), current.deleted {
                        apply(mac, to: &current)
                        current.deleted = false
                        current.dirty = false
                        store.replace(current)
                    }
                } else { throw SyncError.invalidReply }
                continue
            }
            if NoteMarkdown.isBlank(local.markdown) {
                // Blank text is never pushed; one the Mac knows is a delete.
                if local.base == nil { continue }
            }
            var body: [String: Any] = ["op": "put", "id": id, "markdown": local.markdown, "updatedAt": local.updatedAt]
            body["base"] = local.base ?? NSNull()
            let reply = try await exchange(body)
            if let saved = reply["saved"] as? [String: Any], let hash = saved["hash"] as? String {
                guard var current = store.raw(id) else { continue }
                current.base = hash
                // Typing that landed while this was in flight stays queued for the next pass.
                current.dirty = current.markdown != local.markdown || current.deleted
                store.replace(current)
            } else if reply["deleted"] as? Bool == true {
                store.remove(id)
            } else if reply["conflict"] as? Bool == true, let mac = reply["note"] as? [String: Any] {
                try await resolve(id: id, sent: local, mac: mac, store: store, exchange: exchange)
            } else { throw SyncError.invalidReply }
        }
    }

    /// Both sides changed the note. The later edit keeps the note; the other is a conflict copy.
    private static func resolve(id: String, sent: PhoneNote, mac: [String: Any], store: NoteStore, exchange: Exchange) async throws {
        guard var current = store.raw(id), let macHash = mac["hash"] as? String else { throw SyncError.invalidReply }
        let macText = mac["markdown"] as? String
        let macUpdated = (mac["updatedAt"] as? NSNumber)?.int64Value ?? 0
        let phoneText = current.markdown
        if let macText, macUpdated <= current.updatedAt || store.editing.contains(id) {
            // The phone's edit is newer: keep it, push it against the Mac's text, and keep the
            // Mac's text as a copy.
            store.create(markdown: NoteMarkdown.conflictCopy(macText))
            current.base = macHash
            current.dirty = true
            store.replace(current)
            let reply = try await exchange(["op": "put", "id": id, "markdown": phoneText, "base": macHash, "updatedAt": current.updatedAt])
            if let saved = reply["saved"] as? [String: Any], let hash = saved["hash"] as? String, var after = store.raw(id) {
                after.base = hash
                after.dirty = after.markdown != phoneText
                store.replace(after)
            }
            // A second conflict in the same pass waits for the next pass.
        } else {
            // The Mac's edit is newer (or only the Mac has the text): the note becomes the Mac's,
            // the phone's text is kept as a copy that syncs up next.
            if !NoteMarkdown.isBlank(phoneText) {
                store.create(markdown: NoteMarkdown.conflictCopy(phoneText))
            }
            apply(mac, to: &current)
            current.dirty = false
            store.replace(current)
        }
    }

    private static func pull(store: NoteStore, exchange: Exchange) async throws {
        var rows: [[String: Any]] = []
        var after: String?
        repeat {
            try Task.checkCancellation()
            var body: [String: Any] = ["op": "list"]
            if let after { body["after"] = after }
            let page = try await exchange(body)
            guard let list = page["rows"] as? [[String: Any]] else { throw SyncError.invalidReply }
            rows += list
            after = page["next"] as? String
        } while after != nil
        var seen = Set<String>()
        for row in rows {
            guard let id = row["id"] as? String, let hash = row["hash"] as? String else { continue }
            seen.insert(id)
            let local = store.raw(id)
            if var local, local.dirty || store.editing.contains(id) {
                // Waiting to go up; keep the sorter's chips fresh anyway.
                local.kind = row["kind"] as? String
                local.tags = row["tags"] as? [String] ?? []
                store.replace(local)
                continue
            }
            if var local, local.base == hash {
                local.kind = row["kind"] as? String
                local.tags = row["tags"] as? [String] ?? []
                store.replace(local)
                continue
            }
            try Task.checkCancellation()
            let note = try await exchange(["op": "get", "id": id])
            if note["missing"] as? Bool == true { continue }
            guard note["hash"] is String else { throw SyncError.invalidReply }
            // An edit made while this was in flight wins locally; the next pass reconciles it.
            if let now = store.raw(id), now.dirty || store.editing.contains(id) { continue }
            var updated = store.raw(id) ?? PhoneNote(id: id, markdown: "", createdAt: Int64((note["updatedAt"] as? NSNumber)?.int64Value ?? 0), updatedAt: 0)
            apply(note, to: &updated)
            store.replace(updated)
        }
        // A note the Mac no longer has, that this phone did not change, was deleted on the Mac.
        for note in store.notes where note.base != nil && !note.dirty && !seen.contains(note.id) && !store.editing.contains(note.id) {
            store.remove(note.id)
        }
    }

    private static func apply(_ mac: [String: Any], to note: inout PhoneNote) {
        if let hash = mac["hash"] as? String { note.base = hash }
        note.tooLarge = mac["tooLarge"] as? Bool == true
        if let text = mac["markdown"] as? String { note.markdown = text }
        if let updated = (mac["updatedAt"] as? NSNumber)?.int64Value { note.updatedAt = updated }
        note.kind = mac["kind"] as? String
        note.tags = mac["tags"] as? [String] ?? []
    }
}
