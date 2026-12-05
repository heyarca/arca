#if os(iOS)
import ArcaVoiceKit
import Foundation
import Observation

/// The phone's notes and their sync with the Mac, shared by the Memory tab, the editor, the
/// Home Screen quick action and the "새 메모" shortcut.
@MainActor @Observable
final class NoteCenter {
    static let shared = NoteCenter()
    let store: NoteStore
    /// A note to open in Memory once that tab is on screen (quick action, restore, a new note).
    var pendingOpen: String?
    /// A just-created note: the editor brings the keyboard up.
    var focusNote: String?
    private(set) var syncing = false
    private(set) var lastSyncFailed = false
    @ObservationIgnored private var wait: Task<Void, Never>?
    @ObservationIgnored private var again = false

    init() {
        let fixture = ProcessInfo.processInfo.arguments.contains("-arcaNotesFixture")
        store = NoteStore(fileURL: SidebarFixtureMode.isActive || fixture ? nil : Self.fileURL(accountId: ArcaVoiceApp.activeAccountId))
        store.onLocalChange = { [weak self] in self?.scheduleSync(after: .seconds(3)) }
        #if DEBUG && targetEnvironment(simulator)
        if fixture { NoteFixtures.seed(store) }
        #endif
    }

    /// A blank note, opened with the keyboard up.
    func newNote() {
        let id = store.create()
        focusNote = id
        pendingOpen = id
    }

    /// Push local edits and pull the Mac's. Calls while a pass runs fold into one more pass.
    func scheduleSync(after delay: Duration = .zero) {
        guard !SidebarFixtureMode.isActive else { return }
        if syncing { again = true; return }
        wait?.cancel()
        wait = Task { [weak self] in
            if delay > .zero { try? await Task.sleep(for: delay) }
            guard !Task.isCancelled else { return }
            await self?.runSync()
        }
    }

    private func runSync() async {
        syncing = true
        defer { syncing = false }
        repeat {
            again = false
            do {
                try await PhoneRelay.shared.syncNotes(store)
                lastSyncFailed = false
            } catch {
                // Offline, Mac asleep or signed out: everything stays queued on the phone.
                lastSyncFailed = true
                return
            }
        } while again
    }

    private static func fileURL(accountId: String) -> URL {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        let base = support.appendingPathComponent(ArcaEdition.dataFolderName, isDirectory: true)
        guard !AccountStore.isDefault(accountId) else { return base.appendingPathComponent("notes.json") }
        return base.appendingPathComponent("accounts", isDirectory: true)
            .appendingPathComponent(accountId, isDirectory: true)
            .appendingPathComponent("notes.json")
    }
}

#if DEBUG && targetEnvironment(simulator)
/// Invented notes for simulator screenshots (`-arcaNotesFixture`). Nothing here is real.
@MainActor
enum NoteFixtures {
    static func seed(_ store: NoteStore) {
        let base = Int64(Date().timeIntervalSince1970 * 1000)
        let samples: [(String, String?, [String], Int64)] = [
            ("# 주간 장보기\n- [x] 우유\n- [ ] 달걀 한 판\n- [ ] 사과\n- [ ] 커피 원두\n\n> 토요일 오전에 다녀오기", "todo", ["장보기"], 5),
            ("# Juniper 킥오프 정리\n## 결정\n1. 파일럿은 1월 첫 주\n2. 예산은 **다음 주 금요일**까지 확정\n\n## 할 일\n- [ ] 견적서 보내기\n- [ ] 회의록 공유", "followup", ["juniper", "파일럿"], 3_600_000),
            ("아이디어: 회의 끝나면 자동으로 할 일 뽑기\n녹음이 끝나는 순간 정리해서 보여주면 좋겠다", "idea", ["회의"], 86_400_000),
            ("오늘 하루\n산책을 오래 했다. 머리가 맑아졌다.", "journal", [], 2 * 86_400_000),
        ]
        for (markdown, kind, tags, ago) in samples {
            let id = store.create(markdown: markdown)
            guard var note = store.raw(id) else { continue }
            note.updatedAt = base - ago
            note.kind = kind
            note.tags = tags
            note.dirty = false
            note.base = NoteHash.of(markdown)
            store.replace(note)
        }
    }
}
#endif
#endif
