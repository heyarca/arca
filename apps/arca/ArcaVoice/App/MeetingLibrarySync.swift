import ArcaVoiceKit
import CryptoKit
import Foundation
import SwiftData

@MainActor
enum MeetingLibrarySync {
    typealias Object = [String: Any]
    typealias Exchange = @MainActor (Object) async throws -> Object
    enum SyncError: Error { case invalidRecord, conflict }

    private static func bytes(_ value: Any) throws -> Data {
        try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys, .fragmentsAllowed])
    }

    private static func hashes(_ row: Object) throws -> [String:String] {
        try row.mapValues { value in
            SHA256.hash(data: try bytes(value)).map { String(format: "%02x", $0) }.joined()
        }
    }

    private static func payload(_ session: RecordingSession) throws -> Object? {
        guard let wire = SessionWire.forFinishedSession(session) else { return nil }
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .millisecondsSince1970
        guard var row = try JSONSerialization.jsonObject(with: encoder.encode(wire)) as? Object else { throw SyncError.invalidRecord }
        row["participants"] = try JSONSerialization.jsonObject(with: encoder.encode(session.participants))
        return row
    }

    private static func apply(_ row: Object, uid: String, to local: RecordingSession?, context: ModelContext) throws -> RecordingSession {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .millisecondsSince1970
        let wire = try decoder.decode(SessionWire.self, from: bytes(row))
        guard key(wire.uid) == key(uid), wire.stateRaw == SessionState.ready.rawValue,
              SyncRecordingID.isValid(wire.uid) else { throw SyncError.invalidRecord }
        let participants = try decoder.decode([MeetingParticipant].self, from: bytes(row["participants"] ?? []))
        let session = local ?? RecordingSession(title: wire.title, source: .shared, directoryName: uid)
        if local == nil { context.insert(session) }
        // An edit to a note should keep the existing segment objects and their local speaker links.
        var update = wire
        if let local, let current = try payload(local),
           try bytes(current["segments"] ?? []) == bytes(row["segments"] ?? []) { update.segments = [] }
        update.apply(to: session, context: context)
        session.participants = participants
        try context.save()
        return session
    }

    private static func key(_ uid: String) -> String { UUID(uuidString: uid)?.uuidString ?? uid }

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
        guard let object = try JSONSerialization.jsonObject(with: data) as? Object else { throw SyncError.invalidRecord }
        return object
    }

    private static func push(_ row: Object, uid: String, base: String?, exchange: Exchange) async throws -> String {
        let data = try bytes(row)
        guard data.count <= 32 * 1024 * 1024 else { throw SyncError.invalidRecord }
        let transfer = UUID().uuidString
        var offset = 0
        while offset < data.count {
            let end = min(data.count, offset + 96 * 1024)
            var q: Object = ["op":"put", "uid":uid, "upload":transfer, "size":data.count, "offset":offset,
                             "data":data[offset..<end].base64EncodedString()]
            q["base"] = base
            let reply = try await exchange(q)
            if end == data.count, let rev = reply["rev"] as? String { return rev }
            guard end < data.count, reply["offset"] as? Int == end else { throw SyncError.conflict }
            offset = end
        }
        throw SyncError.invalidRecord
    }

    static func run(context: ModelContext, scope: String, exchange: Exchange) async throws {
        let prefix = AccountDefaults.key("meetingLibrary.v1." + scope)
        let defaults = UserDefaults.standard
        var locals = Dictionary(try context.fetch(FetchDescriptor<RecordingSession>()).map { (key($0.directoryName), $0) },
                                uniquingKeysWith: { $0.updatedAt >= $1.updatedAt ? $0 : $1 })
        var firstError: Error?
        var after = ""
        repeat {
            let page = try await exchange(["op":"list","after":after])
            guard let rows = page["rows"] as? [[String:String]] else { throw SyncError.invalidRecord }
            for entry in rows {
                guard let uid = entry["uid"], SyncRecordingID.isValid(uid), let rev = entry["rev"],
                      let id = entry["id"], id > after else { throw SyncError.invalidRecord }
                after = id
                let local = locals.removeValue(forKey: key(uid))
                if let local, local.state != .ready { continue }
                do {
                    try await reconcile(uid: uid, rev: rev, local: local, context: context, defaults: defaults,
                                        marker: prefix + "." + key(uid), exchange: exchange)
                } catch let error as SyncError { firstError = firstError ?? error }
            }
            if rows.count < 64 { break }
        } while true
        for local in locals.values where SyncRecordingID.isValid(local.directoryName) {
            do {
                try await reconcile(uid: local.directoryName, rev: nil, local: local, context: context, defaults: defaults,
                                    marker: prefix + "." + key(local.directoryName), exchange: exchange)
            } catch let error as SyncError { firstError = firstError ?? error }
        }
        if let firstError { throw firstError }
    }

    private static func reconcile(uid: String, rev: String?, local: RecordingSession?, context: ModelContext,
                                  defaults: UserDefaults, marker: String, exchange: Exchange) async throws {
        let checkpoint = defaults.dictionary(forKey: marker)
        let last = checkpoint?["local"] as? [String:String]
        var row = try local.flatMap(payload)
        var fingerprint = try row.map(hashes)
        var next = rev
        if let rev, rev != checkpoint?["rev"] as? String || row == nil {
            var incoming = try await pull(uid, rev: rev, exchange: exchange)
            // Re-read after awaiting network. Edits during a transfer stay pending for the next pass.
            row = try local.flatMap(payload)
            fingerprint = try row.map(hashes)
            let remoteFields = incoming
            if let row, let fingerprint {
                let localNewer = (row["updatedAt"] as? Double ?? 0) > (incoming["updatedAt"] as? Double ?? 0)
                for field in Set(row.keys).union(incoming.keys) where field != "uid" {
                    let changed = last.map { $0[field] != fingerprint[field] } ?? localNewer
                    if changed { incoming[field] = row[field] }
                }
            }
            let saved = try apply(incoming, uid: uid, to: local, context: context)
            guard let normalized = try payload(saved) else { throw SyncError.invalidRecord }
            fingerprint = try hashes(normalized)
            // Imported representation can differ (speaker labels, date precision). Only upload actual local edits.
            if try bytes(incoming) != bytes(remoteFields) { next = try await push(incoming, uid: uid, base: rev, exchange: exchange) }
        } else if let row, rev == nil || fingerprint != last {
            next = try await push(row, uid: uid, base: rev, exchange: exchange)
        }
        if let fingerprint, let next {
            defaults.set(["rev":next, "local":fingerprint] as Object, forKey: marker)
        }
    }
}
