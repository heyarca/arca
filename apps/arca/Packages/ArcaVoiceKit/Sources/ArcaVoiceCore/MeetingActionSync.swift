import CryptoKit
import Foundation

/// The relay stores action items as raw JSON so newer fields survive older readers.
public enum MeetingActionSync {
    public typealias Item = [String: Any]
    public enum MergeError: Error { case invalidItems, conflict }

    private static let deadline = Set(["dueDay", "dueCleared", "due", "dueText"])
    private static let localLinks = Set(["todoTaskUID", "calendarEventID"])

    private static func json(_ value: Any) throws -> Data {
        try JSONSerialization.data(withJSONObject: value, options: [.sortedKeys, .fragmentsAllowed])
    }

    private static func equal(_ a: Any?, _ b: Any?) throws -> Bool {
        try a.map(json) == b.map(json)
    }

    private static func items(_ data: Data) throws -> [Item] {
        guard let result = try JSONSerialization.jsonObject(with: data) as? [Item],
              result.allSatisfy({ $0["text"] is String }) else { throw MergeError.invalidItems }
        return result
    }

    private static func data(_ raw: Any?) throws -> Data? {
        guard let raw, !(raw is NSNull) else { return nil }
        guard let value = raw as? String, let bytes = Data(base64Encoded: value) else {
            throw MergeError.invalidItems
        }
        return bytes
    }

    private static func identity(_ item: Item) throws -> Data {
        try json([item["text"] ?? NSNull(), item["assigneeName"] ?? NSNull(), item["evidence"] ?? NSNull()])
    }

    private static func legacyID(_ signature: Data) -> UUID {
        var b = Array(SHA256.hash(data: signature).prefix(16))
        b[6] = (b[6] & 0x0f) | 0x80
        b[8] = (b[8] & 0x3f) | 0x80
        return UUID(uuid: (b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
                           b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]))
    }

    private static func ids(_ items: [Item], matching anchors: [Item] = []) throws -> [Item] {
        var byIdentity: [Data: Set<UUID>] = [:]
        for item in anchors {
            if let value = item["id"] as? String, let id = UUID(uuidString: value) {
                byIdentity[try identity(item), default: []].insert(id)
            }
        }
        var seen = Set<UUID>()
        return try items.map { item in
            let id: UUID
            if let value = item["id"] as? String {
                guard let known = UUID(uuidString: value) else { throw MergeError.invalidItems }
                id = known
            } else {
                let key = try identity(item)
                let candidates = byIdentity[key, default: []]
                guard candidates.count <= 1 else { throw MergeError.conflict }
                id = candidates.first ?? legacyID(key)
            }
            guard seen.insert(id).inserted else { throw MergeError.conflict }
            var canonical = item
            canonical["id"] = id.uuidString
            return canonical
        }
    }

    public static func checkpoint(_ raw: Any?) throws -> Data? {
        try data(raw).map { try json(ids(items($0)).map { $0.filter { !localLinks.contains($0.key) } }) }
    }

    /// Prepare an initial upload, or patch an existing item without stripping unrecognized fields.
    public static func prepare(_ raw: Any?) throws -> String? {
        guard let contents = try data(raw) else { return nil }
        return try json(ids(items(contents)).map { $0.filter { !localLinks.contains($0.key) } }).base64EncodedString()
    }

    /// Never use links from another device. Reattach this device's links by stable item ID.
    public static func preserveLocalLinks(incoming: Data?, local: Data?) throws -> Data? {
        guard let incoming else { return nil }
        let raw = try items(incoming)
        let here = try ids(local.map(items) ?? [], matching: raw)
        let rows = try ids(raw, matching: here)
        let links = Dictionary(uniqueKeysWithValues: here.map { item in
            (item["id"] as! String, item.filter { localLinks.contains($0.key) })
        })
        return try json(rows.map { item in
            item.filter { !localLinks.contains($0.key) }.merging(links[item["id"] as! String] ?? [:]) { _, local in local }
        })
    }

    public static func edit(_ raw: Data, expected: MeetingNotes.ActionItem,
                            change: (inout Item) -> Void) throws -> Data {
        let decoded = try items(raw)
        var result = try ids(decoded)
        let matches = try decoded.indices.filter { index in
            let item = decoded[index]
            if let id = expected.id { return (item["id"] as? String).flatMap(UUID.init(uuidString:)) == id }
            return try identity(item) == json([expected.text as Any,
                                        expected.assigneeName as Any? ?? NSNull(),
                                        expected.evidence as Any? ?? NSNull()])
        }
        guard matches.count == 1, let index = matches.first else { throw MergeError.conflict }
        change(&result[index])
        return try json(result)
    }

    public static func setDeadline(_ item: inout Item, day: String?) {
        for field in deadline { item.removeValue(forKey: field) }
        if let day {
            item["dueDay"] = day
            item["dueText"] = day
        } else {
            item["dueCleared"] = true
        }
    }

    /// The baseline is the local action representation at the last acknowledged revision.
    /// A deadline is a single field for conflict detection, even with legacy aliases.
    public static func merge(local: Any?, remote: Any?, base: Data?) throws -> String? {
        let localData = try data(local)
        let remoteData = try data(remote)
        guard let localData else { return remote as? String }
        let shared = try base.map(items) ?? []
        let localRaw = try items(localData).map { $0.filter { !localLinks.contains($0.key) } }
        let remoteRaw = try remoteData.map(items)?.map { $0.filter { !localLinks.contains($0.key) } } ?? []
        let remoteWithKeys = remoteRaw.filter { $0["id"] is String }
        let localItems = try ids(localRaw, matching: shared + remoteWithKeys)
        let remoteItems = try ids(remoteRaw, matching: shared + localItems)
        if try equal(localItems, remoteItems) { return remote as? String }
        if base == nil {
            if localItems.isEmpty { return remote as? String }
            if remoteItems.isEmpty { return try json(localItems).base64EncodedString() }
            throw MergeError.conflict
        }
        func keyed(_ rows: [Item]) -> [String: Item] {
            Dictionary(uniqueKeysWithValues: rows.map { ($0["id"] as! String, $0) })
        }
        let both = keyed(shared)
        let localByID = keyed(localItems)
        let remoteByID = keyed(remoteItems)
        var output = [Item]()
        var visited = Set<String>()
        for item in remoteItems + localItems {
            guard let id = item["id"] as? String, visited.insert(id).inserted else { continue }
            let l = localByID[id], r = remoteByID[id], b = both[id]
            func pick(_ local: Any?, _ remote: Any?, _ before: Any?) throws -> Any? {
                if try equal(local, before) { return remote }
                if try equal(remote, before) || equal(local, remote) { return local }
                throw MergeError.conflict
            }
            if let l, let r, let b {
                var merged: Item = ["id": id]
                for field in Set(l.keys).union(r.keys).union(b.keys).subtracting(deadline) where field != "id" {
                    merged[field] = try pick(l[field], r[field], b[field])
                }
                let due = try pick(l.filter { deadline.contains($0.key) }, r.filter { deadline.contains($0.key) },
                                   b.filter { deadline.contains($0.key) }) as? Item ?? [:]
                merged.merge(due) { current, _ in current }
                output.append(merged)
            } else if let picked = try pick(l, r, b) as? Item {
                output.append(picked)
            }
        }
        if try equal(output, remoteItems) { return remote as? String }
        return try json(output).base64EncodedString()
    }
}
