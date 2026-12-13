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

    #if os(macOS)
    private(set) var handoffPaused = false

    func setHandoffPaused(_ paused: Bool) {
        let account = ArcaVoiceApp.activeAccountId
        guard account == AccountStore.currentAccountId(), SyncCenter.shared.busy == .none else { return }
        MacHandoffRelayPause.shared.setPaused(paused, account: account)
        handoffPaused = paused
        SyncCenter.shared.invalidateHandoffAccess()
        debounceTask?.cancel()
        syncRequestedWhileBusy = false
        if !paused { scheduleSync(after: 0) }
    }
    #endif

    @ObservationIgnored private var container: ModelContainer?
    @ObservationIgnored private var loopTask: Task<Void, Never>?
    @ObservationIgnored private var debounceTask: Task<Void, Never>?
    @ObservationIgnored private var syncing = false
    @ObservationIgnored private var syncRequestedWhileBusy = false

    private func finishSync() {
        syncing = false
        guard syncRequestedWhileBusy else { return }
        syncRequestedWhileBusy = false
        scheduleSync()
    }

    func configure(container: ModelContainer) {
        self.container = container
        #if os(macOS)
        handoffPaused = MacHandoffRelayPause.shared.isPaused(account: ArcaVoiceApp.activeAccountId)
        if !handoffPaused { dedupeUIDs() }
        #else
        dedupeUIDs()
        #endif
        #if os(macOS)
        // The Mac is the always-on side: poll so phone-created tasks get
        // picked up and run without the app being touched.
        loopTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                await self?.syncNow()
                // Ambient ops, todo triage, and the Obsidian pull/push all ride
                // the same heartbeat (each throttles itself internally).
                if self?.handoffPaused == false, let context = self?.container?.mainContext {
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
                if self?.handoffPaused == false { await CrashNoteSync.runIfDue() }
                try? await Task.sleep(for: .seconds(60))
            }
        }
        #endif
    }

    /// Push soon (debounced) — call after local mutations.
    func scheduleSync(after seconds: Double = 3) {
        #if os(macOS)
        guard !handoffPaused else { return }
        #endif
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
        let center = SyncCenter.shared
        guard !syncing, let context = container?.mainContext,
              let access = center.relayAccess(allowOffline: true) else { return }
        let relay = access.relay
        syncing = true
        defer { finishSync() }
        do { try await center.checkRepository(access) }
        catch {
            center.recordRelayFailure(error, access: access)
            if !(error is CancellationError) { lastError = UserFacingError.message(for: error) }
            return
        }
        // Setup authorizes only meeting metadata. Keep the broader relay for
        // installations already provisioned outside this flow.
        guard access.permitsLegacyRelay else {
            let error = await syncSessions(access: access, context: context)
            guard center.isCurrent(access) else { return }
            if error == nil { lastSyncAt = .now }
            lastError = error.map { UserFacingError.message(for: $0) }
            return
        }
        // Tasks are one file every device rewrites; sessions, chats and
        // presence are separate files. A tasks.json failure (too big, a bad
        // row, a conflict streak) used to abort the whole cycle, so recordings
        // sat on the phone for two days while the task file was over 1 MiB.
        var taskError: Error?
        do {
            for attempt in 0..<2 {
                let remote = try await relay.pull([TaskWire].self, path: "tasks.json")
                guard center.isCurrent(access) else { return }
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
            center.recordRelayFailure(error, access: access)
            DebugTrace.log("relay: tasks.json sync failed")
        }
        guard center.isCurrent(access) else { return }
        let meetingError = await syncSessions(access: access, context: context)
        guard center.isCurrent(access) else { return }
        if let conversationIDs = await syncChats(access: access, context: context), center.isCurrent(access) {
            await syncChatProjects(access: access, conversationIDs: conversationIDs)
        }
        guard center.isCurrent(access) else { return }
        await syncVitals(access: access)
        guard center.isCurrent(access) else { return }
        await DevicePresenceRelay.sync(relay: relay)
        guard center.isCurrent(access) else { return }
        lastSyncAt = .now
        lastError = (taskError ?? meetingError).map { UserFacingError.message(for: $0) }
        guard taskError == nil else { return }
        #if os(macOS)
        runRelayedTasks(context: context)
        #else
        MacMiniHandoff.watch()
        #endif
    }

    /// Tasks only: pull → merge → push when something changed. Cheap enough to
    /// poll every few seconds while a Mac mini hand-off is out, so its card
    /// moves (보냄 → 하는 중 → 완료) without waiting for the next full sync.
    func refreshTasks() async {
        let center = SyncCenter.shared
        guard !syncing, let context = container?.mainContext,
              let access = center.relayAccess(allowOffline: true), access.permitsLegacyRelay else { return }
        let relay = access.relay
        syncing = true
        defer { finishSync() }
        do {
            try await center.checkRepository(access)
            let remote = try await relay.pull([TaskWire].self, path: "tasks.json")
            guard center.isCurrent(access) else { return }
            let remoteWires = remote.value ?? []
            let merged = merge(remoteWires, into: context)
            if Self.fingerprint(merged) != Self.fingerprint(remoteWires) {
                try await relay.push(merged, path: "tasks.json", sha: remote.sha,
                                     message: "sync from \(Self.deviceName)")
            }
            guard center.isCurrent(access) else { return }
            lastSyncAt = .now
            lastError = nil
        } catch {
            guard center.isCurrent(access) else { return }
            center.recordRelayFailure(error, access: access)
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
    private func syncSessions(access: SyncCenter.RelayAccess, context: ModelContext) async -> Error? {
        let center = SyncCenter.shared
        let relay = access.relay
        let defaults = UserDefaults.standard
        let scope = relay.repositoryScope
        let pulledKey = AccountDefaults.key("relaySessionShas.v2.\(scope)", accountId: access.account)
        let pushedKey = AccountDefaults.key("relaySessionPushedHashes.v2.\(scope)", accountId: access.account)
        var pulledShas = defaults.dictionary(forKey: pulledKey) as? [String: String] ?? [:]
        var pushedHashes = defaults.dictionary(forKey: pushedKey) as? [String: String] ?? [:]

        let listing: [(name: String, sha: String)]
        let locals: [RecordingSession]
        do {
            listing = try await relay.listDirectory(path: "sessions")
            guard center.isCurrent(access) else { return CancellationError() }
            locals = try context.fetch(FetchDescriptor<RecordingSession>())
        } catch {
            center.recordRelayFailure(error, access: access)
            return error
        }
        let shaByName = Dictionary(listing.map { ($0.name, $0.sha) }, uniquingKeysWith: { first, _ in first })
        var firstError: Error?
        // Keep the more complete row when two local rows reference one recording.
        var localByUID = Dictionary(locals.map { ($0.directoryName, $0) }) { a, b in
            (a.segments.count, a.updatedAt) >= (b.segments.count, b.updatedAt) ? a : b
        }
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        encoder.outputFormatting = [.sortedKeys]
        func digest(_ wire: SessionWire) throws -> String {
            SHA256.hash(data: try encoder.encode(wire)).map { String(format: "%02x", $0) }.joined()
        }

        // Each payload must belong to its safe path. If it can't be read or
        // its revision changed after listing, never replace it with local data.
        for entry in listing where pulledShas[entry.name] != entry.sha {
            guard let uid = SyncRecordingID.fromMetadataFilename(entry.name) else { continue }
            do {
                let remote = try await relay.pull(SessionWire.self, path: "sessions/\(entry.name)")
                guard center.isCurrent(access) else { return CancellationError() }
                guard remote.sha == entry.sha, let wire = remote.value, wire.uid == uid else {
                    throw GitHubSyncError.markerMismatch
                }
                let remoteDigest = try digest(wire)
                if let local = localByUID[uid] {
                    if wire.updatedAt > local.updatedAt { wire.apply(to: local, context: context) }
                    else { wire.adoptShare(into: local) }
                } else {
                    let session = RecordingSession(
                        title: wire.title, source: SessionSource(rawValue: wire.sourceRaw) ?? .voiceMemo,
                        directoryName: uid)
                    wire.apply(to: session, context: context)
                    context.insert(session)
                    localByUID[uid] = session
                }
                pulledShas[entry.name] = entry.sha
                pushedHashes[entry.name] = remoteDigest
            } catch {
                center.recordRelayFailure(error, access: access)
                guard center.isCurrent(access) else { return error }
                if firstError == nil { firstError = error }
            }
        }
        do { try context.save() }
        catch { return error }

        for session in localByUID.values {
            guard center.isCurrent(access) else { return CancellationError() }
            guard SyncRecordingID.isValid(session.directoryName),
                  let wire = SessionWire.forFinishedSession(session),
                  let fingerprint = try? digest(wire) else { continue }
            let filename = "\(session.directoryName).json"
            let remoteSha = shaByName[filename]
            if let remoteSha {
                guard pulledShas[filename] == remoteSha, pushedHashes[filename] != fingerprint else { continue }
            }
            do {
                let newSha = try await relay.push(wire, path: "sessions/\(filename)", sha: remoteSha,
                                                  message: "session sync from \(Self.deviceName)")
                guard center.isCurrent(access) else { return CancellationError() }
                pushedHashes[filename] = fingerprint
                pulledShas[filename] = newSha
            } catch {
                center.recordRelayFailure(error, access: access)
                guard center.isCurrent(access) else { return error }
                if firstError == nil { firstError = error }
            }
        }

        defaults.set(pulledShas, forKey: pulledKey)
        defaults.set(pushedHashes, forKey: pushedKey)
        if firstError == nil { center.recordMeetingSync(access) }
        return firstError
    }

    // MARK: - Capture traces (why a recording paused)

    /// Uploads the capture/recording trace of a finished recording next to the
    /// session in arca-brain, so a recording that paused can be diagnosed from
    /// the server. Lines are pre-filtered by `DebugTrace.captureLines`.
    func uploadCaptureTrace(directoryName: String, since start: Date) {
        Task { @MainActor in
            let center = SyncCenter.shared
            guard SyncRecordingID.isValid(directoryName), let access = center.relayAccess(),
                  access.permitsLegacyRelay else { return }
            let lines = DebugTrace.captureLines(since: start)
            guard !lines.isEmpty else { return }
            let path = "traces/\(Self.deviceName)/\(directoryName).log"
            do {
                try await center.checkRepository(access)
                try await access.relay.pushRaw(Data(lines.joined(separator: "\n").utf8), path: path, sha: nil,
                                               message: "capture trace from \(Self.deviceName)")
            } catch {
                center.recordRelayFailure(error, access: access)
                DebugTrace.log("relay: capture trace upload failed")
            }
        }
    }

    // MARK: - Chats (one file per conversation)

    /// Syncs the existing recent working set. Older chats stay on their
    /// original device unless they'd already been shared to this repository.
    private func syncChats(access: SyncCenter.RelayAccess, context: ModelContext) async -> Set<String>? {
        let center = SyncCenter.shared
        let relay = access.relay
        let defaults = UserDefaults.standard
        let accountId = access.account
        let scope = relay.repositoryScope
        let pulledKey = AccountDefaults.key("relayChatShas.v2.\(scope)", accountId: accountId)
        let pushedKey = AccountDefaults.key("relayChatPrints.v3.\(scope)", accountId: accountId)
        var pulledShas = defaults.dictionary(forKey: pulledKey) as? [String: String] ?? [:]
        var pushedPrints = defaults.dictionary(forKey: pushedKey) as? [String: String] ?? [:]

        guard let listing = try? await relay.listDirectory(path: "chats"), center.isCurrent(access),
              let all = try? context.fetch(FetchDescriptor<ChatLogEntry>()) else { return nil }
        var remoteShaByName = Dictionary(listing.map { ($0.name, $0.sha) }, uniquingKeysWith: { first, _ in first })
        var byConversation = Dictionary(grouping: all.filter { !PhoneChatStorage.isLocal($0.conversationId) },
                                        by: \.conversationId)
        var sharedIDs = Set<String>()
        var pulledWires: [String: ChatWire] = [:]

        // Never replace a remote file we couldn't successfully read and merge.
        for (name, sha) in listing where name.hasSuffix(".json") {
            guard center.isCurrent(access) else { return nil }
            let id = String(name.dropLast(".json".count))
            guard !PhoneChatStorage.isLocal(id) else { continue }
            if pulledShas[name] != sha {
                guard let remote = try? await relay.pull(ChatWire.self, path: "chats/\(name)"),
                      remote.sha == sha, let wire = remote.value, wire.conversationId == id else { continue }
                guard center.isCurrent(access) else { return nil }
                wire.merge(into: byConversation[id] ?? [], context: context)
                do { try context.save() }
                catch { return nil }
                if let group = wire.projectName, !group.isEmpty {
                    ChatProjectsStore.shared.adoptLegacyGroup(conversationId: id, projectName: group)
                }
                pulledShas[name] = sha
                pulledWires[id] = wire
            }
            sharedIDs.insert(id)
        }
        guard let merged = try? context.fetch(FetchDescriptor<ChatLogEntry>()) else { return nil }
        byConversation = Dictionary(grouping: merged.filter { !PhoneChatStorage.isLocal($0.conversationId) },
                                    by: \.conversationId)
        let cutoff = Date.now.addingTimeInterval(-Double(Self.chatWindowDays) * 86_400)
        let recent = byConversation
            .map { (id: $0.key, entries: $0.value, last: $0.value.map(\.createdAt).max() ?? .distantPast) }
            .filter { $0.last >= cutoff }
            .sorted { ($0.last, $0.id) > ($1.last, $1.id) }
            .prefix(Self.chatConversationLimit)

        for (id, entries, _) in recent {
            guard center.isCurrent(access) else { return nil }
            let filename = "\(id).json"
            let remoteSha = remoteShaByName[filename]
            guard remoteSha == nil || sharedIDs.contains(id) else { continue }
            let local = ChatWire(conversationId: id, entries: entries)
            let fingerprint = local.fingerprint
            if let remoteSha, pushedPrints[filename] == "\(remoteSha)|\(fingerprint)" { continue }
            let wire: ChatWire
            if let remoteSha {
                let remote: ChatWire
                if let pulled = pulledWires[id] {
                    remote = pulled
                } else {
                    guard let pulled = try? await relay.pull(ChatWire.self, path: "chats/\(filename)"),
                          pulled.sha == remoteSha, let revision = pulled.value,
                          revision.conversationId == id else { continue }
                    remote = revision
                }
                wire = remote.includingLocal(local)
                if wire.fingerprint == remote.fingerprint {
                    pushedPrints[filename] = "\(remoteSha)|\(fingerprint)"
                    continue
                }
            } else {
                wire = local
            }
            guard center.isCurrent(access) else { return nil }
            do {
                let sha = try await relay.push(wire, path: "chats/\(filename)", sha: remoteSha,
                                               message: "chat sync from \(Self.deviceName)")
                guard center.isCurrent(access) else { return nil }
                pulledShas[filename] = sha
                pushedPrints[filename] = "\(sha)|\(fingerprint)"
                remoteShaByName[filename] = sha
                sharedIDs.insert(id)
            } catch {
                center.recordRelayFailure(error, access: access)
                continue
            }
        }
        guard center.isCurrent(access) else { return nil }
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
    private func syncChatProjects(access: SyncCenter.RelayAccess, conversationIDs: Set<String>) async {
        let center = SyncCenter.shared
        let relay = access.relay
        let store = ChatProjectsStore.shared
        guard store.allowsRelay(to: relay.repositoryScope) else { return }
        let path = "chat-projects.json"
        for attempt in 0..<2 {
            do {
                let remote = try await relay.pullRawWithSha(path: path)
                let remoteState = try remote.data.map(ChatProjectsState.decoded(from:)) ?? ChatProjectsState()
                guard center.isCurrent(access), store.allowsRelay(to: relay.repositoryScope) else { return }
                if remote.data != nil { store.absorb(remoteState) }
                let outgoing = store.state.relayProjection(conversationIDs: conversationIDs, preserving: remoteState)
                guard outgoing != remoteState else { return }
                try await relay.pushRaw(try outgoing.encoded(), path: path, sha: remote.sha,
                                        message: "chat projects from \(Self.deviceName)")
                return
            } catch GitHubRelay.RelayError.conflict where attempt == 0 {
                continue
            } catch {
                center.recordRelayFailure(error, access: access)
                DebugTrace.log("relay: chat projects sync failed")
                return
            }
        }
    }

    // MARK: - Vitals (body + focus, one file per day)

    /// The Mac has no HealthKit, so the only way it can show the user's body is
    /// through this relay — and the only way a meal spoken to the Mac reaches
    /// Apple Health is for the phone to pick it up here.
    private func syncVitals(access: SyncCenter.RelayAccess) async {
        let center = SyncCenter.shared
        let relay = access.relay
        let engine = VitalsEngine.shared
        guard !ArcaEdition.isBeta else { return }
        let changed = await VitalsRelay.sync(relay: relay, scope: VitalsEngine.relayScope(for: relay),
                                             deviceName: Self.deviceName) {
            center.isCurrent(access) && engine.canShare(to: relay)
        }
        if changed, center.isCurrent(access), engine.canShare(to: relay) { engine.reloadAfterRelay() }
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

    // MARK: - Meeting share claim

    /// "Approve and send" asks the relay right before sending: re-pull this
    /// meeting's record (stop if another device already shared it), then push
    /// our claim against the sha we just saw, so a concurrent writer makes the
    /// push conflict instead of both devices mailing. nil when no relay is set
    /// up on this device — then the local claim is all there is.
    func shareGate(for session: RecordingSession) -> MeetingShare.RelayGate? {
        let center = SyncCenter.shared
        guard SyncRecordingID.isValid(session.directoryName),
              let access = center.relayAccess(allowOffline: true) else { return nil }
        let relay = access.relay
        let path = "sessions/\(session.directoryName).json"
        let state = ShareClaimState(session: session)
        return MeetingShare.RelayGate(
            latest: {
                let remote = try await relay.pull(SessionWire.self, path: path)
                guard center.isCurrent(access) else { throw CancellationError() }
                state.sha = remote.sha
                state.remote = remote.value
                return remote.value.map {
                    .init(sharedAt: $0.sharedAt, sharedTo: $0.sharedTo,
                          sharedSlackChannel: $0.sharedSlackChannel, sharedReceipts: $0.sharedReceipts,
                          needsReconciliation: $0.sharedNeedsReconciliation == true)
                }
            },
            pushClaim: {
                guard center.isCurrent(access) else { throw CancellationError() }
                // Only the claim is ours to write: keep the other device's
                // copy (it may be newer than ours) and add the share fields.
                // The regular sync still decides the rest by its own rules.
                let note = state.session.note
                var wire = state.remote ?? SessionWire(state.session)
                wire.sharedAt = note?.sharedAt
                wire.sharedNeedsReconciliation = note?.sharedNeedsReconciliation == true ? true : nil
                wire.sharedTo = note?.sharedTo
                wire.sharedSlackChannel = note?.sharedSlackChannel
                wire.sharedReceipts = note?.sharedReceipts
                try await relay.push(wire, path: path, sha: state.sha,
                                     message: "share claim from \(Self.deviceName)")
            })
    }
}

/// The record `shareGate` re-pulled, so the claim push is a compare-and-swap.
@MainActor private final class ShareClaimState {
    let session: RecordingSession
    var sha: String?
    var remote: SessionWire?
    init(session: RecordingSession) { self.session = session }
}
