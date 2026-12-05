import Foundation

/// One row of the Mac chat list the relay sends. `updatedAt` is optional: older Macs do not send it.
struct RelayThread: Codable, Identifiable, Hashable {
    struct Diff: Codable, Hashable { let additions: Int; let deletions: Int }
    let id: String
    let title: String
    var projectId: String?
    var projectTitle: String?
    var updatedAt: String?
    // Card fields (desktop `threadStatus` / card tier), sent by Macs with the phone-remote update.
    var status: String?
    var tier: Int?
    var pinned: Bool?
    var main: Bool?
    var provider: String?
    var model: String?
    var branch: String?
    var diff: Diff?
    var waitingSince: String?
}

/// One list section. `title == nil` is the no-project section ("Other chats"); the view names it.
struct PhoneThreadSection: Identifiable, Equatable {
    let id: String
    let title: String?
    let threads: [RelayThread]
}

enum PhoneThreadSections {
    /// Projects by name, the no-project section last like the desktop sidebar, newest chat first in
    /// each. A project id without a title counts as no project, so there is one "other" section.
    /// Chats without a usable `updatedAt` keep the Mac's order, after the dated ones.
    static func group(_ threads: [RelayThread]) -> [PhoneThreadSection] {
        var order: [String] = []
        var rows: [String: [RelayThread]] = [:]
        for thread in threads {
            let key = projectTitle(thread) == nil ? "" : (thread.projectId ?? "")
            if rows[key] == nil { order.append(key) }
            rows[key, default: []].append(thread)
        }
        let projects = order.filter { !$0.isEmpty }.sorted { a, b in
            let left = rows[a].flatMap { projectTitle($0[0]) } ?? ""
            let right = rows[b].flatMap { projectTitle($0[0]) } ?? ""
            return left == right ? a < b : left.localizedStandardCompare(right) == .orderedAscending
        }
        return (projects + (rows[""] == nil ? [] : [""])).map { key in
            PhoneThreadSection(id: key, title: rows[key].flatMap { projectTitle($0[0]) }, threads: newestFirst(rows[key] ?? []))
        }
    }

    private static func projectTitle(_ thread: RelayThread) -> String? {
        guard thread.projectId != nil, let title = thread.projectTitle?.trimmingCharacters(in: .whitespacesAndNewlines),
              !title.isEmpty else { return nil }
        return title
    }

    private static func newestFirst(_ threads: [RelayThread]) -> [RelayThread] {
        let plain = ISO8601DateFormatter()
        let fractional = ISO8601DateFormatter()
        fractional.formatOptions.insert(.withFractionalSeconds)
        let dated = threads.enumerated().map { index, thread in
            (index, thread, thread.updatedAt.flatMap { fractional.date(from: $0) ?? plain.date(from: $0) })
        }
        return dated.sorted { a, b in
            switch (a.2, b.2) {
            case let (x?, y?): x == y ? a.0 < b.0 : x > y
            case (_?, nil): true
            case (nil, _?): false
            case (nil, nil): a.0 < b.0
            }
        }.map(\.1)
    }
}
