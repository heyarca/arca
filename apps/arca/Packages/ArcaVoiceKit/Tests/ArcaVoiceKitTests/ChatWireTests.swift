import Foundation
import SwiftData
import Testing
import ArcaVoiceKit

@MainActor
struct ChatWireTests {
    private let epoch = Date(timeIntervalSince1970: 1_700_000_000)

    private func turn(_ text: String, offset: TimeInterval, hadImage: Bool = false) -> ChatWire.Turn {
        ChatWire.Turn(role: "user", text: text, createdAt: epoch.addingTimeInterval(offset), hadImage: hadImage)
    }

    private func roundTrip(_ wire: ChatWire) throws -> ChatWire {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        return try decoder.decode(ChatWire.self, from: encoder.encode(wire))
    }

    private func wire(_ turns: [ChatWire.Turn]) -> ChatWire {
        ChatWire(conversationId: "fixture", projectName: "Synthetic project", updatedAt: epoch, turns: turns)
    }

    private func store() throws -> ModelContainer {
        let schema = Schema([ChatLogEntry.self])
        return try ModelContainer(for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    }

    @Test func encodedTurnsKeepPrecisionAndLegacyDateField() throws {
        struct Legacy: Decodable { let turns: [LegacyTurn] }
        struct LegacyTurn: Decodable { let createdAt: Date }
        let original = wire([turn("Hello", offset: 0.125), turn("Hello", offset: 0.75)])
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        let data = try encoder.encode(original)
        #expect(try decoder.decode(ChatWire.self, from: data) == original)
        #expect(try decoder.decode(Legacy.self, from: data).turns.map(\.createdAt) == [epoch, epoch])
    }

    @Test func ambiguousLegacyMatchesPreserveAllTurnsAndConverge() throws {
        let container = try store()
        let context = container.mainContext
        let old = ChatLogEntry(role: "user", text: "Hello", conversationId: "fixture", createdAt: epoch)
        context.insert(old)
        try context.save()
        let incoming = wire([turn("Hello", offset: 0.125), turn("Hello", offset: 0.75), turn("Different", offset: 0.75)])
        #expect(incoming.merge(into: [old], context: context) == 3)
        try context.save()
        let rows = try context.fetch(FetchDescriptor<ChatLogEntry>())
        #expect(rows.count == 4)
        #expect(rows.contains { $0 === old })
        #expect(incoming.merge(into: rows, context: context) == 0)
        #expect(old.projectName == nil)
        let first = incoming.includingLocal(.init(conversationId: "fixture", entries: rows))
        let second = try roundTrip(first).includingLocal(.init(conversationId: "fixture", entries: rows))
        #expect(first.turns.count == 4)
        #expect(first.fingerprint == second.fingerprint)
    }

    @Test(arguments: [false, true])
    func pullThenPushRetainsPreciseRemoteFields(appendingLocalTurn: Bool) throws {
        let container = try store()
        let context = container.mainContext
        let legacy = ChatLogEntry(role: "user", text: "With image", conversationId: "fixture", createdAt: epoch)
        context.insert(legacy)
        try context.save()
        let original = wire([turn("With image", offset: 0.125, hadImage: true)])
        let downloaded = try roundTrip(original)
        #expect(downloaded.merge(into: [legacy], context: context) == 0)

        if appendingLocalTurn {
            context.insert(ChatLogEntry(role: "user", text: "New local turn", conversationId: "fixture",
                                       createdAt: epoch.addingTimeInterval(1.25)))
            try context.save()
        }
        let rows = try context.fetch(FetchDescriptor<ChatLogEntry>())
        let local = ChatWire(conversationId: "fixture", entries: rows)
        let outgoing = downloaded.includingLocal(local)
        #expect(outgoing.turns.first == original.turns.first)
        if appendingLocalTurn {
            #expect(outgoing.turns == original.turns + [turn("New local turn", offset: 1.25)])
        } else {
            #expect(outgoing.fingerprint == downloaded.fingerprint)
        }

        let pulledAgain = try roundTrip(outgoing)
        #expect(pulledAgain.merge(into: rows, context: context) == 0)
        #expect(pulledAgain.includingLocal(local).fingerprint == outgoing.fingerprint)
        #expect(legacy.createdAt == epoch)
        #expect(legacy.imageData == nil)
        #expect(legacy.projectName == nil)
    }
}
