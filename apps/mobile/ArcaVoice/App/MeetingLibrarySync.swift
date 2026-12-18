import ArcaVoiceKit
import CryptoKit
import Foundation
import SwiftData

@MainActor
enum MeetingLibrarySync {
    typealias Object = [String: Any]
    typealias Exchange = @MainActor (Object) async throws -> Object
    enum SyncError: Error, Equatable { case invalidRecord, conflict, actionConflict, transcriptConflict }

    private static let actionKey = "actionItemsJSON"
    private static let shareAuthority = "shareAuthorityV1"
    private static let authorityKey = "." + shareAuthority
    private static let macOrigin = "macOriginV1"
    private static let shareKeys: Set<String> = [
        "sharedAt", "sharedTo", "sharedSlackChannel", "sharedReceipts", "sharedNeedsReconciliation"
    ]
    private static let localOnlyKeys: Set<String> = ["uid", "sourceRaw", "roughMarkdown", "enhancedMarkdown"]

    private static func actionSync<T>(_ block: () throws -> T) throws -> T {
        do { return try block() }
        catch MeetingActionSync.MergeError.conflict { throw SyncError.actionConflict }
        catch { throw SyncError.invalidRecord }
    }

    private static func bytes(_ value: Any) throws -> Data {
        try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys, .fragmentsAllowed])
    }

    private static func hashes(_ row: Object) throws -> [String:String] {
        try row.mapValues { value in
            SHA256.hash(data: try bytes(value)).map { String(format: "%02x", $0) }.joined()
        }
    }

    private static func payload(_ session: RecordingSession) throws -> Object? {
        guard var wire = SessionWire.forFinishedSession(session) else { return nil }
        // A local typed draft is not a library edit. Existing legacy relay
        // text stays on its record without replacing a device's private draft.
        wire.roughMarkdown = nil
        wire.enhancedMarkdown = nil
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .millisecondsSince1970
        guard var row = try JSONSerialization.jsonObject(with: encoder.encode(wire)) as? Object else { throw SyncError.invalidRecord }
        var participants = session.participants
        for index in participants.indices { participants[index].relayed = nil }
        row["participants"] = try JSONSerialization.jsonObject(with: encoder.encode(participants))
        if let instant = wire.sharedAt { row["sharedAt"] = (instant.timeIntervalSince1970 * 1000).rounded() }
        return row
    }

    private static func decode(_ row: Object, uid: String) throws -> SessionWire {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .millisecondsSince1970
        guard let wire = try? decoder.decode(SessionWire.self, from: bytes(row)),
              key(wire.uid) == key(uid), wire.stateRaw == SessionState.ready.rawValue,
              SyncRecordingID.isValid(wire.uid) else { throw SyncError.invalidRecord }
        return wire
    }

    private static func apply(_ row: Object, uid: String, originHost: String?, to local: RecordingSession?,
                              context: ModelContext) throws -> RecordingSession {
        var update = try decode(row, uid: uid)
        let participants: [MeetingParticipant]?
        do {
            participants = try row["participants"].map { try JSONDecoder().decode([MeetingParticipant].self, from: bytes($0)) }
        } catch { throw SyncError.invalidRecord }
        update.actionItemsJSON = try actionSync {
            try MeetingActionSync.preserveLocalLinks(incoming: update.actionItemsJSON, local: local?.note?.actionItemsJSON)
        }
        let session = local ?? RecordingSession(title: update.title, source: .shared, directoryName: uid)
        if local == nil { context.insert(session) }
        if let originHost, session.locallyAuthoredForSharing != true {
            // The library did not yet have a local replica source on early clients.
            #if os(iOS)
            let isReplica = session.source == .shared || session.source == .macMeeting
            #else
            let isReplica = session.source == .shared
            #endif
            if isReplica, row[macOrigin] as? Bool == true, update.sourceRaw == SessionSource.macMeeting.rawValue,
               session.meetingLibraryOriginHost == nil || session.meetingLibraryOriginHost == originHost {
                session.source = .shared
                session.locallyAuthoredForSharing = false
                session.meetingLibraryOriginHost = originHost
            } else if session.meetingLibraryOriginHost == originHost {
                session.meetingLibraryOriginHost = nil
            }
        }
        update.roughMarkdown = nil
        update.enhancedMarkdown = nil
        update.sourceRaw = session.sourceRaw
        update.apply(to: session, context: context, libraryRelay: true)
        if let participants {
            session.participants = participants.map { incoming in
                var incoming = incoming
                let current = session.participants.first { participantIdentity($0) == participantIdentity(incoming) }
                incoming.relayed = current.map { $0.email == incoming.email && $0.relayed != true } == true ? nil : true
                let emailOrigin = incoming.emailOrigin ?? incoming.origin
                if emailOrigin != .typed && emailOrigin != .calendar {
                    incoming.email = nil
                    incoming.emailOrigin = nil
                }
                return incoming
            }
        }
        try context.save()
        return session
    }

    private static func participantIdentity(_ p: MeetingParticipant) -> String {
        p.rosterId?.uuidString ?? p.email?.lowercased() ?? p.name.lowercased()
    }

    private static func key(_ uid: String) -> String { UUID(uuidString: uid)?.uuidString ?? uid }

    private static func deletedKey(_ uid: String, accountID: String) -> String {
        AccountDefaults.key("meetingLibrary.deleted.v1." + key(uid), accountId: accountID)
    }

    static func recordLocalDeletion(_ uid: String, accountID: String, defaults: UserDefaults = .standard) {
        guard SyncRecordingID.isValid(uid) else { return }
        defaults.set(true, forKey: deletedKey(uid, accountID: accountID))
    }

    static func hasUnsupportedSharePeer(for uid: String, accountID: String = AccountStore.currentAccountId(),
                                        defaults: UserDefaults = .standard) -> Bool {
        let marker = "." + key(uid)
        let prefix = AccountDefaults.key("meetingLibrary.v1.", accountId: accountID)
        return defaults.dictionaryRepresentation().keys.contains { checkpoint in
            guard checkpoint.hasPrefix(prefix), checkpoint.hasSuffix(marker) else { return false }
            let scope = String(checkpoint.dropLast(marker.count))
            return !defaults.bool(forKey: scope + authorityKey)
        }
    }

    static func canShareHere(_ session: RecordingSession, accountID: String = AccountStore.currentAccountId(),
                             defaults: UserDefaults = .standard, audioExists: (String) -> Bool) -> Bool {
        #if os(iOS)
        if hasUnsupportedSharePeer(for: session.directoryName, accountID: accountID, defaults: defaults) { return false }
        #endif
        return session.locallyAuthoredForSharing ?? provesLegacyLocalOrigin(session, accountID: accountID,
                                                                           defaults: defaults, audioExists: audioExists)
    }

    private static func provesLegacyLocalOrigin(_ session: RecordingSession, accountID: String,
                                                defaults: UserDefaults, audioExists: (String) -> Bool) -> Bool {
        let uid = session.directoryName
        guard session.locallyAuthoredForSharing == nil,
              [.voiceMemo, .watchMemo, .imported, .macMeeting].contains(session.source),
              SyncRecordingID.isValid(uid), !session.audioAssets.isEmpty else { return false }
        #if os(iOS)
        // A Mac library replica was not recorded by this phone.
        guard session.source != .macMeeting else { return false }
        #endif
        let library = AccountDefaults.key("meetingLibrary.v1.", accountId: accountID)
        let github = AccountDefaults.key("relaySessionShas.v2.", accountId: accountID)
        let checkpoint = "." + key(uid)
        let filename = uid + ".json"
        for (name, raw) in defaults.dictionaryRepresentation() {
            if name.hasPrefix(library), name.hasSuffix(checkpoint) { return false }
            if name.hasPrefix(github), let shas = raw as? [String: String],
               shas.keys.contains(where: { $0.caseInsensitiveCompare(filename) == .orderedSame }) { return false }
        }
        return session.audioAssets.contains { asset in
            let path = asset.relativePath
            return path.hasPrefix(uid + "/") && !path.split(separator: "/").contains("..") && audioExists(path)
        }
    }

    private static func pull(_ uid: String, rev: String, exchange: Exchange) async throws -> Object {
        var data = Data()
        repeat {
            let q: Object = ["op":"get", "uid":uid, "rev":rev, "offset":data.count]
            let reply = try await exchange(q)
            guard let size = reply["size"] as? Int, size <= 32 * 1024 * 1024,
                  let raw = reply["data"] as? String, let chunk = Data(base64Encoded: raw),
                  !chunk.isEmpty, data.count + chunk.count <= size else { throw SyncError.conflict }
            data.append(chunk)
            if data.count == size { break }
        } while true
        guard let object = (try? JSONSerialization.jsonObject(with: data)) as? Object else { throw SyncError.invalidRecord }
        return object
    }

    private static func push(_ row: Object, uid: String, base: String?, exchange: Exchange) async throws -> String {
        var upload = row
        upload.removeValue(forKey: macOrigin)
        let data = try bytes(upload)
        guard data.count <= 32 * 1024 * 1024 else { throw SyncError.invalidRecord }
        let transfer = UUID().uuidString
        var offset = 0
        while offset < data.count {
            let end = min(data.count, offset + 96 * 1024)
            var q: Object = ["op":"put", "uid":uid, "upload":transfer, "size":data.count, "offset":offset,
                             "data":data[offset..<end].base64EncodedString()]
            q["base"] = base
            let reply = try await exchange(q)
            if reply["reason"] as? String == "actionItems" { throw SyncError.actionConflict }
            if end == data.count, let rev = reply["rev"] as? String { return rev }
            guard end < data.count, reply["offset"] as? Int == end else { throw SyncError.conflict }
            offset = end
        }
        throw SyncError.invalidRecord
    }

    static func run(context: ModelContext, scope: String, hostID: String? = nil,
                    accountID: String = AccountStore.currentAccountId(), defaults: UserDefaults = .standard,
                    audioExists: (String) -> Bool = { _ in false },
                    reportActionConflict: (String, Bool) -> Void = { _, _ in },
                    reportTranscriptConflict: (String, Bool) -> Void = { _, _ in },
                    exchange send: Exchange) async throws {
        func exchange(_ query: Object) async throws -> Object {
            var query = query
            query[shareAuthority] = true
            return try await send(query)
        }
        let prefix = AccountDefaults.key("meetingLibrary.v1." + scope, accountId: accountID)
        var locals = Dictionary(try context.fetch(FetchDescriptor<RecordingSession>()).map { (key($0.directoryName), $0) },
                                uniquingKeysWith: { $0.updatedAt >= $1.updatedAt ? $0 : $1 })
        var firstError: SyncError?
        func reconcileRecord(uid: String, rev: String?, local: RecordingSession?, supported: Bool) async throws {
            do {
                try await reconcile(uid: uid, rev: rev, local: local, context: context, defaults: defaults,
                                    marker: prefix + "." + key(uid), deletion: deletedKey(uid, accountID: accountID),
                                    originHost: supported ? hostID : nil, shareSupported: supported,
                                    accountID: accountID, audioExists: audioExists, exchange: exchange)
                reportActionConflict(key(uid), false)
                reportTranscriptConflict(key(uid), false)
            } catch let error as SyncError {
                if error == .actionConflict { reportActionConflict(key(uid), true) }
                if error == .transcriptConflict { reportTranscriptConflict(key(uid), true) }
                firstError = firstError ?? error
            }
        }
        var after = ""
        var supported = false
        repeat {
            let page = try await exchange(["op":"list", "after":after])
            guard let rows = page["rows"] as? [Any] else { throw SyncError.invalidRecord }
            supported = page[shareAuthority] as? Bool == true
            defaults.set(supported, forKey: prefix + authorityKey)
            let pageStart = after
            for raw in rows {
                guard let entry = raw as? Object else { firstError = firstError ?? .invalidRecord; continue }
                let uid = entry["uid"] as? String
                let local = uid.flatMap { locals.removeValue(forKey: key($0)) }
                guard let id = entry["id"] as? String, id > after else {
                    firstError = firstError ?? .invalidRecord
                    continue
                }
                after = id
                guard let uid, SyncRecordingID.isValid(uid), let rev = entry["rev"] as? String else {
                    firstError = firstError ?? .invalidRecord
                    continue
                }
                if let local {
                    guard !local.isDeleted, local.state == .ready else { continue }
                    // An older peer can still send a copy it already holds. Remember its
                    // presence without claiming that this record has reconciled.
                    if !supported, local.locallyAuthoredForSharing != false {
                        let marker = prefix + "." + key(uid)
                        if defaults.dictionary(forKey: marker) == nil { defaults.set([:], forKey: marker) }
                        continue
                    }
                }
                try await reconcileRecord(uid: uid, rev: rev, local: local, supported: supported)
            }
            if rows.count < 64 { break }
            guard after > pageStart else { throw SyncError.invalidRecord }
        } while true
        for local in locals.values where supported && !local.isDeleted && local.source != .shared && SyncRecordingID.isValid(local.directoryName) {
            try await reconcileRecord(uid: local.directoryName, rev: nil, local: local, supported: supported)
        }
        if let firstError { throw firstError }
    }

    private static func rosterID(_ row: Object) -> String {
        (row["rosterId"] as? String ?? row["email"] as? String ?? row["name"] as? String ?? "").lowercased()
    }

    private static func rosterFingerprint(_ rows: [Object]) throws -> [String:String] {
        try Dictionary(rows.map { row in
            let data = try bytes(row)
            let fingerprint = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
            return (rosterID(row), fingerprint)
        }, uniquingKeysWith: { first, _ in first })
    }

    private static func overlayRoster(_ local: [Object], on remote: [Object]) -> [Object] {
        let keys = ["name", "email", "origin", "emailOrigin", "confirmed", "rosterId"]
        var rows = Dictionary(grouping: remote.reversed(), by: rosterID)
        return local.map { edited in
            guard var original = rows[rosterID(edited)]?.popLast() else { return edited }
            for key in keys { original[key] = edited[key] }
            return original
        }
    }

    // A turn's timing and channel identify it while spelling and speaker fields
    // may change. Ambiguous timing collisions are never paired by array position.
    private static let turnFields = ["text", "speakerName", "speakerKey", "isFinal"]
    private typealias TurnBase = [String: [[Data]]]

    private static func turnID(_ turn: Object) throws -> String {
        let timing = ["start", "end", "channelRaw"].map { turn[$0] ?? NSNull() }
        return Data(SHA256.hash(data: try bytes(timing))).base64EncodedString()
    }

    private static func turnBase(_ turns: [Object]) throws -> TurnBase {
        let groups = try Dictionary(grouping: turns) { try turnID($0) }
        return try groups.mapValues { group in
            try group.map { turn in
                try turnFields.map { field in
                    let value: Any = turn[field] ?? (field == "isFinal" ? true as Any : NSNull())
                    return Data(SHA256.hash(data: try bytes(value)))
                }
            }
        }
    }

    private static func mergeTurns(_ local: [Object], on remote: [Object], base checkpoint: Data?,
                                   sameRevision: Bool) throws -> [Object] {
        // An empty local processing result is not a request to delete the transcript.
        guard !local.isEmpty else { return remote }
        let edited = try turnBase(local)
        let current = try turnBase(remote)
        guard edited != current else { return remote }
        let base: TurnBase
        if let checkpoint {
            guard let stored = try? PropertyListDecoder().decode(TurnBase.self, from: checkpoint) else {
                throw SyncError.transcriptConflict
            }
            base = stored
        } else if sameRevision {
            // An older checkpoint has a revision but no per-turn snapshot. Only
            // use the remote as a baseline if it is still at that revision.
            base = current
        } else {
            throw SyncError.transcriptConflict
        }

        let baseIDs = Set(base.keys), editedIDs = Set(edited.keys), currentIDs = Set(current.keys)
        if !baseIDs.subtracting(editedIDs.union(currentIDs)).isEmpty {
            let localAdded = editedIDs.subtracting(baseIDs), remoteAdded = currentIDs.subtracting(baseIDs)
            // Both replaced timing on a deleted turn, and the new turns may be the
            // same line resegmented differently. Don't add two versions of it.
            if !localAdded.isEmpty, !remoteAdded.isEmpty, localAdded != remoteAdded { throw SyncError.transcriptConflict }
        }

        let localRows = try Dictionary(grouping: local) { try turnID($0) }
        let remoteRows = try Dictionary(grouping: remote) { try turnID($0) }
        var changes: [String: [Object]] = [:]
        for id in baseIDs.union(editedIDs) {
            guard edited[id] != base[id], edited[id] != current[id] else { continue }
            if (base[id]?.count ?? 0) > 1 || (localRows[id]?.count ?? 0) > 1 || (remoteRows[id]?.count ?? 0) > 1 {
                throw SyncError.transcriptConflict
            }
            if let before = base[id]?.first, let wanted = edited[id]?.first, let latest = current[id]?.first,
               let localTurn = localRows[id]?.first, var remoteTurn = remoteRows[id]?.first {
                for (i, field) in turnFields.enumerated() where wanted[i] != before[i] {
                    guard latest[i] == before[i] || latest[i] == wanted[i] else { throw SyncError.transcriptConflict }
                    remoteTurn[field] = localTurn[field]
                }
                changes[id] = [remoteTurn]
            } else {
                guard current[id] == base[id] else { throw SyncError.transcriptConflict }
                changes[id] = localRows[id] ?? []
            }
        }
        let merged = try remote.compactMap { turn -> Object? in
            if let changed = changes[try turnID(turn)] { return changed.first }
            return turn
        }
        return try merged + local.filter {
            let id = try turnID($0)
            return !currentIDs.contains(id) && changes[id] != nil
        }
    }

    private static func mergeLocalChanges(_ row: Object, fingerprint: [String:String], last: [String:String]?,
                                          rosterBase: [String:String]?, turns: Data?, sameRevision: Bool,
                                          stored: inout Object) throws {
        let localNewer = (row["updatedAt"] as? Double ?? 0) > (stored["updatedAt"] as? Double ?? 0)
        let keys = Set(row.keys).union(last?.keys.map { $0 } ?? [])
        for field in keys.subtracting(localOnlyKeys).subtracting(shareKeys) where field != actionKey {
            let changed = last.map { $0[field] != fingerprint[field] } ?? localNewer
            guard changed else { continue }
            if field == "segments", let local = row[field] as? [Object], let remote = stored[field] as? [Object] {
                stored[field] = try mergeTurns(local, on: remote, base: turns, sameRevision: sameRevision)
            } else if field == "participants", let local = row[field] as? [Object], let remote = stored[field] as? [Object] {
                let overlay = overlayRoster(local, on: remote)
                if let rosterBase {
                    let updated = try rosterFingerprint(local)
                    let changes = Set(rosterBase.keys).union(updated.keys).filter { rosterBase[$0] != updated[$0] }
                    let byID = Dictionary(overlay.map { (rosterID($0), $0) }, uniquingKeysWith: { first, _ in first })
                    let existing = Set(remote.map(rosterID))
                    stored[field] = remote.compactMap { changes.contains(rosterID($0)) ? byID[rosterID($0)] : $0 }
                        + overlay.filter { changes.contains(rosterID($0)) && !existing.contains(rosterID($0)) }
                } else {
                    stored[field] = overlay
                }
            } else {
                stored[field] = row[field]
            }
        }
    }

    private static func reconcile(uid: String, rev: String?, local: RecordingSession?, context: ModelContext,
                                  defaults: UserDefaults, marker: String, deletion: String, originHost: String?,
                                  shareSupported: Bool, accountID: String, audioExists: (String) -> Bool,
                                  exchange: Exchange) async throws {
        guard !defaults.bool(forKey: deletion) else { return }
        let checkpoint = defaults.dictionary(forKey: marker)
        let last = checkpoint?["local"] as? [String:String]
        var row = try local.flatMap(payload)
        var fingerprint = try row.map(hashes)
        var next = rev
        if let rev {
            if rev == checkpoint?["rev"] as? String, let fingerprint, fingerprint == last { return }
            var incoming = try await pull(uid, rev: rev, exchange: exchange)
            guard !defaults.bool(forKey: deletion) else { return }
            let remoteFields = incoming
            let wire = try decode(incoming, uid: uid)
            // Adopt share claims even when ordinary edits cannot reconcile. This must
            // not change the title, transcript, deadlines or participant edits in flight.
            if let local, wire.adoptShare(into: local) { try context.save() }
            row = try local.flatMap(payload)
            fingerprint = try row.map(hashes)
            if let row, let fingerprint {
                try mergeLocalChanges(row, fingerprint: fingerprint, last: last,
                                      rosterBase: checkpoint?["roster"] as? [String:String],
                                      turns: checkpoint?["turns"] as? Data, sameRevision: rev == checkpoint?["rev"] as? String,
                                      stored: &incoming)
                if last.map({ $0[actionKey] != fingerprint[actionKey] }) ?? true {
                    incoming[actionKey] = try actionSync {
                        try MeetingActionSync.merge(local: row[actionKey], remote: incoming[actionKey],
                                                    base: checkpoint?["actions"] as? Data)
                    }
                }
                if shareSupported {
                    for field in shareKeys { incoming[field] = row[field] }
                }
            }
            let confirmOrigin = shareSupported && incoming[macOrigin] as? Bool == true && incoming["confirmAuthorityV1"] as? Bool == true
            if try bytes(incoming) != bytes(remoteFields) || confirmOrigin {
                next = try await push(incoming, uid: uid, base: rev, exchange: exchange)
                guard !defaults.bool(forKey: deletion) else { return }
                // Do not replace edits made after this upload started.
                if try local.flatMap(payload).map(hashes) != fingerprint { return }
            }
            let saved = try apply(incoming, uid: uid, originHost: originHost, to: local, context: context)
            guard let normalized = try payload(saved) else { throw SyncError.invalidRecord }
            fingerprint = try hashes(normalized)
            row = normalized
        } else if let local, row != nil {
            // Persist proof before a successful first upload can create a checkpoint.
            // A matching remote row or any existing relay history is ambiguous.
            if shareSupported, provesLegacyLocalOrigin(local, accountID: accountID, defaults: defaults, audioExists: audioExists) {
                local.locallyAuthoredForSharing = true
                try context.save()
            }
            var participants = local.participants
            var assignedIdentity = false
            for index in participants.indices where participants[index].rosterId == nil {
                participants[index].rosterId = UUID()
                assignedIdentity = true
            }
            if assignedIdentity {
                local.participants = participants
                try context.save()
            }
            guard var upload = try payload(local) else { throw SyncError.invalidRecord }
            fingerprint = try hashes(upload)
            upload[actionKey] = try actionSync { try MeetingActionSync.prepare(upload[actionKey]) }
            next = try await push(upload, uid: uid, base: nil, exchange: exchange)
            guard !defaults.bool(forKey: deletion) else { return }
            if try payload(local).map(hashes) != fingerprint { return }
            let saved = try apply(upload, uid: uid, originHost: nil, to: local, context: context)
            row = try payload(saved)
            fingerprint = try row.map(hashes)
        }
        if let fingerprint, let next {
            var value: Object = ["rev": next, "local": fingerprint]
            if let roster = row?["participants"] as? [Object] { value["roster"] = try rosterFingerprint(roster) }
            if let segments = row?["segments"] as? [Object] { value["turns"] = try PropertyListEncoder().encode(turnBase(segments)) }
            value["actions"] = try actionSync { try MeetingActionSync.checkpoint(row?[actionKey]) }
            defaults.set(value, forKey: marker)
        }
    }
}
