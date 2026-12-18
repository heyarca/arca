import Foundation
import SwiftData

// Only account selection is supplied by the fixture. The compiled exchange,
// ChatLogEntry schema and PhoneChatStorage come directly from the app sources.
enum AccountStore { static func currentAccountId() -> String { "fixture-local" } }
enum ArcaVoiceApp { static let activeAccountId = "fixture-local" }

@main @MainActor
struct PhoneFixture {
    static func main() async throws {
        let args = CommandLine.arguments
        let schema = Schema([ChatLogEntry.self])
        let config = ModelConfiguration(schema: schema, url: URL(fileURLWithPath: args[1]))
        let store = try ModelContainer(for: schema, configurations: config)
        let context = store.mainContext
        let mode = args[2]
        if mode == "offline" {
            context.insert(ChatLogEntry(role: "user", text: "Offline 🌱", conversationId: "iphone-local-fixture"))
            try context.save()
        } else if mode == "append" {
            let rows = try context.fetch(FetchDescriptor<ChatLogEntry>())
            let remote = rows.first { $0.libraryMessageID == "m:one" }!
            context.insert(ChatLogEntry(role: "user", text: "Phone follow-up", conversationId: remote.conversationId))
            try context.save()
        } else if mode == "check" {
            let rows = try context.fetch(FetchDescriptor<ChatLogEntry>())
            precondition(rows.count == 3)
            let remote = rows.first { $0.libraryMessageID == "m:one" }!
            precondition(remote.text == String(repeating: "가🌱", count: 17000))
            let reply = rows.first { $0.text == "Phone follow-up" }!
            precondition(reply.conversationId == remote.conversationId && reply.libraryThreadID == remote.libraryThreadID)
            precondition(Set(rows.compactMap(\.libraryMessageID)).count == 3)
        } else {
            try await ChatLibrarySync.run(context: context) { body in
                var req = URLRequest(url: URL(string: args[3] + "/v3/chats/sync")!)
                req.httpMethod = "POST"
                req.setValue("Bearer " + String(repeating: "a", count: 64), forHTTPHeaderField: "Authorization")
                req.setValue("application/json", forHTTPHeaderField: "Content-Type")
                req.httpBody = try JSONSerialization.data(withJSONObject: body)
                let (data, response) = try await URLSession.shared.data(for: req)
                guard (response as? HTTPURLResponse)?.statusCode == 200,
                      let page = try JSONSerialization.jsonObject(with: data) as? [String: Any] else { throw URLError(.badServerResponse) }
                return page
            }
        }
    }
}
