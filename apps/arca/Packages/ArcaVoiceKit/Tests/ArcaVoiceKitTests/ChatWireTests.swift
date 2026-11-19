import Foundation
import SwiftData
import Testing
import ArcaVoiceKit

@MainActor
struct ChatWireTests {
    private let epoch = Date(timeIntervalSince1970: 1_700_000_000)

    private func turn(_ text: String, offset: TimeInterval) -> ChatWire.Turn {
        ChatWire.Turn(role: "user", text: text, createdAt: epoch.addingTimeInterval(offset), hadImage: false)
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

    @Test func mergePreservesSeparateSameSecondTurnsAndDoesNotDuplicateLegacyRows() throws {
        let container = try store()
        let context = container.mainContext
        let old = ChatLogEntry(role: "user", text: "Hello", conversationId: "fixture", createdAt: epoch)
        context.insert(old)
        try context.save()
        let incoming = wire([turn("Hello", offset: 0.125), turn("Hello", offset: 0.75), turn("Different", offset: 0.75)])
        #expect(incoming.merge(into: [old], context: context) == 2)
        try context.save()
        let rows = try context.fetch(FetchDescriptor<ChatLogEntry>())
        #expect(rows.count == 3)
        #expect(rows.contains { $0 === old })
        #expect(incoming.merge(into: rows, context: context) == 0)
        #expect(old.projectName == "Synthetic project")
    }
}
