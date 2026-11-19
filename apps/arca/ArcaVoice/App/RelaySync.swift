import CryptoKit
import Foundation
import SwiftData
import ArcaVoiceKit

/// Keeps every device's task list converged through the arca-brain repo, and
/// turns the Mac into the household agent: tasks tossed on the iPhone relay
/// here and the Mac runs them (Claude for research/drafts, Codex for actions),
/// pushing results back for the phone to see.
@MainActor
@Observable
final class RelaySync {
    static let shared = RelaySync()

    private(set) var lastSyncAt: Date?
    private(set) var lastError: String?

    @ObservationIgnored private var container: ModelContainer?
    @ObservationIgnored private var loopTask: Task<Void, Never>?
    @ObservationIgnored private var debounceTask: Task<Void, Never>?
    @ObservationIgnored private var syncing = false
    @ObservationIgnored private var syncRequestedWhileBusy = false

    private var activeRelay: GitHubRelay? {
        let accountId = ArcaVoiceApp.activeAccountId
        guard AccountStore.currentAccountId() == accountId else { return nil }
        return GitHubRelay(accountId: accountId)
    }

    private func finishSync() {
        syncing = false
        guard syncRequestedWhileBusy else { return }
        syncRequestedWhileBusy = false
        scheduleSync()
    }

    func configure(container: ModelContainer) {
        self.container = container
        dedupeUIDs()
        #if os(macOS)
        // The Mac is the always-on side: poll so phone-created tasks get
        // picked up and run without the app being touched.
        loopTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                await self?.syncNow()
                // Ambient ops, todo triage, and the Obsidian pull/push all ride
                // the same heartbeat (each throttles itself internally).
                if let context = self?.container?.mainContext {
                    await AmbientOps.shared.harvest(context: context)
                    await AmbientOps.shared.autoBriefIfDue(context: context)
                    TodoTriage.sweepIfDue(context: context)
                    await ObsidianAutoImport.runIfDue(context: context)
                    // Exports anything the phone or watch recorded (their own
                    // export path is macOS-only, so it never ran for them), then
                    // writes the evening day note once past the digest hour.
                    await NightlyDigest.shared.runIfDue(context: context)
                    await FinalPassRunner.backfillMemoriesIfNeeded(context: context)
                    FinalPassRunner.markSilentRecordings(context: context)
                }
                // Crashes from the phone can only reach the vault via the Mac.
                await CrashNoteSync.runIfDue()
                try? await Task.sleep(for: .seconds(60))
            }
        }
        #endif
    }

    /// Push soon (debounced) — call after local mutations.
    func scheduleSync(after seconds: Double = 3) {
        debounceTask?.cancel()
        debounceTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            guard !Task.isCancelled, let self else { return }
            if self.syncing {
                self.syncRequestedWhileBusy = true
            } else {
                await self.syncNow()
            }
        }
    }

    /// One full pull → merge → push cycle (with one conflict retry).
    func syncNow() async {
        guard !syncing, let context = container?.mainContext,
              let relay = activeRelay else { return }
        syncing = true
        defer { finishSync() }
        // Tasks are one file every device rewrites; sessions, chats and
        // presence are separate files. A tasks.json failure (too big, a bad
        // row, a conflict streak) used to abort the whole cycle, so recordings
        // sat on the phone for two days while the task file was over 1 MiB.
        var taskError: Error?
        do {
            for attempt in 0..<2 {
                let remote = try await relay.pull([TaskWire].self, path: "tasks.json")
                let merged = merge(remote.value ?? [], into: context)
                do {
                    try await relay.push(merged, path: "tasks.json", sha: remote.sha,
                                         message: "sync from \(Self.deviceName)")
                    break
                } catch GitHubRelay.RelayError.conflict where attempt == 0 {
                    continue
                }
            }
        } catch {
            taskError = error
            DebugTrace.log("relay: tasks.json sync failed, syncing sessions anyway — \(error)")
        }
        await syncSessions(relay: relay, context: context)
        if let conversationIDs = await syncChats(relay: relay, context: context) {
            await syncChatProjects(relay: relay, conversationIDs: conversationIDs)
        }
        await syncVitals(relay: relay)
        await DevicePresenceRelay.sync(relay: relay)
        lastSyncAt = .now
        lastError = taskError.map { UserFacingError.message(for: $0) }
        guard taskError == nil else { return }
        #if os(macOS)
        runRelayedTasks(context: context)
        #else
        MacMiniHandoff.watch()
        #endif
    }

    // MARK: - Live session (transcript while still recording)

    /// Pushes the recording in progress to `live/<uid>.json` so the Mac mini
    /// can read the conversation within a minute instead of after the final
    /// pass and the next foreground sync. Separate directory on purpose:
    /// `sessions/` is the shared library every device imports, and a row in
    /// `.recording` there would look like a killed recording to the Mac app.
    /// Returns the new blob sha (pass it back next time), or the old one on
    /// failure — a live push is best-effort and never blocks recording.
    func pushLive(_ session: RecordingSession, sha: String?) async -> String? {
        guard let relay = GitHubRelay() else { return sha }
        var wire = SessionWire(session)
        wire.updatedAt = .now
        // The row's duration is only set at stop; readers window by it.
        if wire.duration == 0 {
            wire.duration = max(Date.now.timeIntervalSince(session.createdAt),
                                wire.segments.map(\.end).max() ?? 0)
        }
        let path = "live/\(session.directoryName).json"
        let message = "live session from \(Self.deviceName)"
        do {
            return try await relay.push(wire, path: path, sha: sha, message: message)
        } catch GitHubRelay.RelayError.conflict {
            // A resumed recording (or a lost response) left the file there.
            guard let remote = try? await relay.pull(SessionWire.self, path: path) else { return nil }
            return try? await relay.push(wire, path: path, sha: remote.sha, message: message)
        } catch {
            DebugTrace.log("relay: live push failed — \(error)")
            return sha
        }
    }

    /// Tasks only: pull → merge → push when something changed. Cheap enough to
    /// poll every few seconds while a Mac mini hand-off is out, so its card
    /// moves (보냄 → 하는 중 → 완료) without waiting for the next full sync.
    func refreshTasks() async {
        guard !syncing, let context = container?.mainContext,
              let relay = activeRelay else { return }
        syncing = true
        defer { finishSync() }
        do {
            let remote = try await relay.pull([TaskWire].self, path: "tasks.json")
            let remoteWires = remote.value ?? []
            let merged = merge(remoteWires, into: context)
            if Self.fingerprint(merged) != Self.fingerprint(remoteWires) {
                try await relay.push(merged, path: "tasks.json", sha: remote.sha,
                                     message: "sync from \(Self.deviceName)")
            }
            lastSyncAt = .now
            lastError = nil
        } catch {
            lastError = UserFacingError.message(for: error)
        }
    }

    private static func fingerprint(_ wires: [TaskWire]) -> [String] {
        wires.map { "\($0.uid)|\($0.stateRaw)|\($0.updatedAt.timeIntervalSince1970)|\($0.resultMarkdown?.count ?? -1)" }
            .sorted()
    }

    // MARK: - Sessions (transcripts + notes; audio stays local)

    /// One shared library across devices: push finished local sessions the
    /// other side hasn't seen, pull remote ones we don't have (or that got
    /// newer notes). Change detection is content-hash for pushes and blob-sha
    /// for pulls, so steady state costs one directory listing.
    private func syncSessions(relay: GitHubRelay, context: ModelContext) async {
        let defaults = UserDefaults.standard
        var pulledShas = (defaults.dictionary(forKey: "relaySessionShas") as? [String: String]) ?? [:]
        var pushedHashes = (defaults.dictionary(forKey: "relaySessionPushedHashes") as? [String: String]) ?? [:]

        guard let listing = try? await relay.listDirectory(path: "sessions") else { return }
        var remoteShaByName = [String: String]()
        for entry in listing { remoteShaByName[entry.name] = entry.sha }

        let locals = (try? context.fetch(FetchDescriptor<RecordingSession>())) ?? []
        // Two rows can share a directory (a Watch file delivered twice, a
        // start-time save that failed); `uniqueKeysWithValues` trapped on that
        // and crashed every launch. Keep the row with more in it.
        var localByUID = Dictionary(locals.map { ($0.directoryName, $0) }) { a, b in
            (a.segments.count, a.updatedAt) >= (b.segments.count, b.updatedAt) ? a : b
        }

        // Pull: new/changed remote sessions.
        for entry in listing where pulledShas[entry.name] != entry.sha {
            guard let remote = try? await relay.pull(SessionWire.self, path: "sessions/\(entry.name)"),
                  let wire = remote.value else { continue }
            if let local = localByUID[wire.uid] {
                if wire.updatedAt > local.updatedAt {
                    wire.apply(to: local, context: context)
                }
            } else {
                let session = RecordingSession(
                    title: wire.title,
                    source: SessionSource(rawValue: wire.sourceRaw) ?? .voiceMemo,
                    directoryName: wire.uid)
                wire.apply(to: session, context: context)
                context.insert(session)
                localByUID[wire.uid] = session
            }
            pulledShas[entry.name] = entry.sha
        }
        try? context.save()

        // Push: finished sessions whose content changed since the last push.
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        encoder.outputFormatting = [.sortedKeys]
        for session in localByUID.values
        where session.state == .ready && (!session.segments.isEmpty || session.note != nil) {
            let wire = SessionWire(session)
            guard let blob = try? encoder.encode(wire) else { continue }
            let digest = SHA256.hash(data: blob).map { String(format: "%02x", $0) }.joined()
            let filename = "\(session.directoryName).json"
            guard pushedHashes[filename] != digest else { continue }
            do {
                let newSha = try await relay.push(wire, path: "sessions/\(filename)",
                                                  sha: remoteShaByName[filename],
                                                  message: "session sync from \(Self.deviceName)")
                pushedHashes[filename] = digest
                pulledShas[filename] = newSha
            } catch {
                continue
            }
        }

        defaults.set(pulledShas, forKey: "relaySessionShas")
        defaults.set(pushedHashes, forKey: "relaySessionPushedHashes")
    }

    // MARK: - Capture traces (why a recording paused)

    /// Uploads the capture/recording trace of a finished recording next to the
    /// session in arca-brain, so a recording that paused can be diagnosed from
    /// the server. Lines are pre-filtered by `DebugTrace.captureLines`.
    func uploadCaptureTrace(directoryName: String, since start: Date) {
        Task { @MainActor in
            guard let relay = GitHubRelay() else { return }
            let lines = DebugTrace.captureLines(since: start)
            guard !lines.isEmpty else { return }
            let path = "traces/\(Self.deviceName)/\(directoryName).log"
            do {
                try await relay.pushRaw(Data(lines.joined(separator: "\n").utf8), path: path, sha: nil,
                                        message: "capture trace from \(Self.deviceName)")
            } catch {
                DebugTrace.log("relay: capture trace upload failed — \(error)")
            }
        }
    }

    // MARK: - Chats (one file per conversation)

    /// Syncs the existing recent working set. Older chats stay on their
    /// original device unless they'd already been shared to this repository.
    private func syncChats(relay: GitHubRelay, context: ModelContext) async -> Set<String>? {
        let defaults = UserDefaults.standard
        let accountId = ArcaVoiceApp.activeAccountId
        let scope = relay.repositoryScope
        let pulledKey = AccountDefaults.key("relayChatShas.v2.\(scope)", accountId: accountId)
        let pushedKey = AccountDefaults.key("relayChatPrints.v2.\(scope)", accountId: accountId)
        var pulledShas = defaults.dictionary(forKey: pulledKey) as? [String: String] ?? [:]
        var pushedPrints = defaults.dictionary(forKey: pushedKey) as? [String: String] ?? [:]

        guard let listing = try? await relay.listDirectory(path: "chats"),
              let all = try? context.fetch(FetchDescriptor<ChatLogEntry>()) else { return nil }
        var remoteShaByName = Dictionary(listing.map { ($0.name, $0.sha) }, uniquingKeysWith: { first, _ in first })
        var byConversation = Dictionary(grouping: all, by: \.conversationId)
        var sharedIDs = Set<String>()
        var legacyGroups: [String: String] = [:]

        // Never replace a remote file we couldn't successfully read and merge.
        for (name, sha) in listing where name.hasSuffix(".json") {
            let id = String(name.dropLast(".json".count))
            if pulledShas[name] != sha {
                guard let remote = try? await relay.pull(ChatWire.self, path: "chats/\(name)"),
                      remote.sha == sha, let wire = remote.value, wire.conversationId == id else { continue }
                wire.merge(into: byConversation[id] ?? [], context: context)
                do { try context.save() }
                catch { return nil }
                if let group = wire.projectName, !group.isEmpty {
                    ChatProjectsStore.shared.adoptLegacyGroup(conversationId: id, projectName: group)
                    legacyGroups[id] = group
                }
                pulledShas[name] = sha
                pushedPrints[name] = "\(sha)|\(wire.fingerprint)"
            }
            sharedIDs.insert(id)
        }
        guard let merged = try? context.fetch(FetchDescriptor<ChatLogEntry>()) else { return nil }
        byConversation = Dictionary(grouping: merged, by: \.conversationId)
        let cutoff = Date.now.addingTimeInterval(-Double(Self.chatWindowDays) * 86_400)
        let recent = byConversation
            .map { (id: $0.key, entries: $0.value, last: $0.value.map(\.createdAt).max() ?? .distantPast) }
            .filter { $0.last >= cutoff }
            .sorted { ($0.last, $0.id) > ($1.last, $1.id) }
            .prefix(Self.chatConversationLimit)

        for (id, entries, _) in recent {
            guard AccountStore.currentAccountId() == accountId, !Task.isCancelled else { break }
            let filename = "\(id).json"
            let remoteSha = remoteShaByName[filename]
            guard remoteSha == nil || sharedIDs.contains(id) else { continue }
            var wire = ChatWire(conversationId: id, entries: entries)
            if let remoteSha, pushedPrints[filename] == "\(remoteSha)|\(wire.fingerprint)" { continue }
            if wire.projectName == nil, let remoteSha {
                // A cached pull stamp doesn't contain the wire's old group
                // label. Read it before updating a previously shared chat.
                if let group = legacyGroups[id] {
                    wire.projectName = group
                } else if let old = try? await relay.pull(ChatWire.self, path: "chats/\(filename)"), old.sha == remoteSha {
                    wire.projectName = old.value?.projectName
                } else {
                    continue
                }
            }
            // Even a previously shared chat needs a new push if its remote
            // file has been removed or replaced since our last successful push.
            let fingerprint = wire.fingerprint
            if let remoteSha, pushedPrints[filename] == "\(remoteSha)|\(fingerprint)" { continue }
            guard AccountStore.currentAccountId() == accountId, !Task.isCancelled else { break }
            do {
                let sha = try await relay.push(wire, path: "chats/\(filename)", sha: remoteSha,
                                               message: "chat sync from \(Self.deviceName)")
                pulledShas[filename] = sha
                pushedPrints[filename] = "\(sha)|\(fingerprint)"
                remoteShaByName[filename] = sha
                sharedIDs.insert(id)
            } catch {
                continue
            }
        }
        defaults.set(pulledShas, forKey: pulledKey)
        defaults.set(pushedPrints, forKey: pushedKey)
        return sharedIDs
    }

    private static let chatWindowDays = 30
    private static let chatConversationLimit = 60

    // MARK: - Chat projects (one shared file)

    /// Projects, placements and titles: one small document every device
    /// merges into (`ChatProjectsState.merged`), so a rename or a manual move
    /// on one device lands on the other without either losing its own edits.
    private func syncChatProjects(relay: GitHubRelay, conversationIDs: Set<String>) async {
        let store = ChatProjectsStore.shared
        guard store.allowsRelay(to: relay.repositoryScope) else { return }
        let path = "chat-projects.json"
        for attempt in 0..<2 {
            do {
                let remote = try await relay.pullRawWithSha(path: path)
                let remoteState = try remote.data.map(ChatProjectsState.decoded(from:)) ?? ChatProjectsState()
                guard store.allowsRelay(to: relay.repositoryScope) else { return }
                if remote.data != nil { store.absorb(remoteState) }
                let outgoing = store.state.relayProjection(conversationIDs: conversationIDs, preserving: remoteState)
                guard outgoing != remoteState else { return }
                try await relay.pushRaw(try outgoing.encoded(), path: path, sha: remote.sha,
                                        message: "chat projects from \(Self.deviceName)")
                return
            } catch GitHubRelay.RelayError.conflict where attempt == 0 {
                continue
            } catch {
                DebugTrace.log("relay: chat projects sync failed — \(error)")
                return
            }
        }
    }

    // MARK: - Vitals (body + focus, one file per day)

    /// The Mac has no HealthKit, so the only way it can show the user's body is
    /// through this relay — and the only way a meal spoken to the Mac reaches
    /// Apple Health is for the phone to pick it up here.
    private func syncVitals(relay: GitHubRelay) async {
        let engine = VitalsEngine.shared
        guard engine.isEnabled else { return }
        let changed = await VitalsRelay.sync(relay: relay,
                                             share: engine.shareToRelay,
                                             deviceName: Self.deviceName)
        if changed { engine.reloadAfterRelay() }
    }

    /// Applies remote wires onto local records (per-uid: keep whichever side
    /// is further along; ties go to the newest update) and returns the union.
    private func merge(_ wires: [TaskWire], into context: ModelContext) -> [TaskWire] {
        let locals = (try? context.fetch(FetchDescriptor<TodoTask>())) ?? []
        var byUID = Dictionary(locals.map { ($0.uid, $0) }) { first, _ in first }
        for wire in wires {
            if let local = byUID[wire.uid] {
                let localRank = TodoTask.rank(of: local.state)
                let wireRank = TodoTask.rank(of: TaskState(rawValue: wire.stateRaw) ?? .open)
                let wireWins = wireRank > localRank
                    || (wireRank == localRank && wire.updatedAt > local.updatedAt)
                if wireWins {
                    let before = local.state
                    wire.apply(to: local)
                    MacMiniHandoff.noteTransition(local, from: before)
                }
            } else {
                let task = TodoTask(title: wire.title)
                wire.apply(to: task)
                task.uid = wire.uid
                context.insert(task)
                byUID[wire.uid] = task
            }
        }
        // Tombstones stay a week (long enough for every device to see the
        // deletion), then leave both the store and the relay file for good.
        let tombstoneCutoff = Date.now.addingTimeInterval(-7 * 86_400)
        for (uid, task) in byUID where task.state == .trashed && task.updatedAt < tombstoneCutoff {
            context.delete(task)
            byUID[uid] = nil
        }
        try? context.save()
        // Stable order: an unchanged task list must encode to identical bytes,
        // or every sync round commits a reshuffled tasks.json.
        return byUID.values.sorted { $0.uid.uuidString < $1.uid.uuidString }.map(TaskWire.init)
    }

    #if os(macOS)
    /// The Mac agent: classify unjudged relay arrivals, then run anything the
    /// user tossed on another device (state == .tossed) or that the autonomy
    /// level lets ARCA take end-to-end without being asked.
    private func runRelayedTasks(context: ModelContext) {
        let tasks = (try? context.fetch(FetchDescriptor<TodoTask>())) ?? []
        // `arca:*` hand-offs belong to the Mac mini's Hermes ARCA — never run them here too.
        for task in tasks where !task.isMacMiniHandoff {
            switch task.state {
            case .open where task.autonomyRationale.isEmpty && task.sourceRaw != "mac":
                Task { @MainActor in
                    await TaskEngine.shared.classify(task)
                    task.touch()
                    try? context.save()
                    // Full delegation: if the trust level covers it, the Mac
                    // just does it — that's what "arca it" means.
                    if task.isTossable() {
                        BrainClient.track("auto_executed")
                        TaskEngine.shared.toss(task)
                    }
                    self.scheduleSync()
                }
            case .tossed:
                // Tossed elsewhere (e.g. iPhone) — the Mac actually runs it.
                TaskEngine.shared.toss(task)
                scheduleSync(after: 10)
            default:
                break
            }
        }
    }
    #endif

    /// A one-time safety net: rows migrated before `uid` existed can share a
    /// generated value — regenerate duplicates so relay identity is unique.
    private func dedupeUIDs() {
        guard let context = container?.mainContext,
              let tasks = try? context.fetch(FetchDescriptor<TodoTask>()) else { return }
        var seen = Set<UUID>()
        for task in tasks {
            if seen.contains(task.uid) { task.uid = UUID() }
            seen.insert(task.uid)
        }
        try? context.save()
    }

    private static var deviceName: String {
        #if os(macOS)
        return "mac"
        #else
        return "iphone"
        #endif
    }
}
