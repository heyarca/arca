import Foundation
import Testing
@testable import ArcaVoiceCore

@MainActor
@Suite struct MemoryCopyTests {
    @MainActor final class Server {
        let folder = URL.temporaryDirectory.appending(path: UUID().uuidString)
        var user = "A"
        var credential: MemoryCopy.Identity? = ("local", "d1.fixture.sig")
        var epoch = "one"
        var time = Date(timeIntervalSince1970: 1799049600)
        var pages: [Int: Data] = [:]
        var cursors: [Int] = []
        var answers: [[String: Any]] = []
        var unreachable = false
        var offline = false
        var refused: String?
        var changeDuringPage = false
        var statusCalls = 0

        init() throws {
            pages[0] = try Data(contentsOf: #require(Bundle.module.url(forResource: "memory-page", withExtension: "json")))
        }

        deinit { try? FileManager.default.removeItem(at: folder) }

        func client() -> MemoryCopy {
            MemoryCopy(directory: folder, current: { self.credential }, now: { self.time }, transport: respond)
        }

        func respond(_ request: URLRequest) async throws -> (Data, Int) {
            #expect(request.value(forHTTPHeaderField: "x-arca-device") == credential?.token)
            if unreachable { throw URLError(.notConnectedToInternet) }
            let url = try #require(request.url)
            if url.path == "/api/arca/me" { return (Data("{\"linked\":true,\"userId\":\"\(user)\"}".utf8), 200) }
            #expect(request.value(forHTTPHeaderField: "x-arca-expected-owner") == user)
            switch url.path {
            case "/api/memory":
                statusCalls += 1
                if epoch.isEmpty { return (Data(#"{"on":false,"records":0}"#.utf8), 200) }
                return (Data("{\"on\":true,\"epoch\":\"\(epoch)\",\"records\":5,\"updatedAt\":\"2027-01-04T00:00:00.000Z\"}".utf8), 200)
            case "/api/memory/records":
                let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []
                #expect(items.first { $0.name == "epoch" }?.value == epoch)
                let after = Int(items.first { $0.name == "after" }?.value ?? "") ?? -1
                cursors.append(after)
                if changeDuringPage { credential = ("new", "d1.next.sig") }
                return (pages[after] ?? Data("{\"records\":[],\"more\":false,\"change\":\(after)}".utf8), 200)
            case "/api/memory/answers":
                let payload = try #require(request.httpBody)
                let body = try #require(JSONSerialization.jsonObject(with: payload) as? [String: Any])
                #expect(body["epoch"] as? String == epoch)
                answers.append(body)
                if offline { throw URLError(.notConnectedToInternet) }
                if let refused { return (try JSONEncoder().encode(["error": refused]), refused == "promise" ? 404 : 409) }
                return (try JSONEncoder().encode(["id": body["id"] as? String]), 200)
            default: throw URLError(.badURL)
            }
        }

        func addPromisePage() throws {
            let page = try #require(pages[0])
            var first = try #require(JSONSerialization.jsonObject(with: page) as? [String: Any])
            first["more"] = true
            pages[0] = try JSONSerialization.data(withJSONObject: first)
            pages[6] = Data(#"{"change":7,"more":false,"records":[{"id":"q","kind":"promise","revision":4,"wakeAt":"2027-01-03T11:00:00Z","body":{"action":"Call","promisor":"friend","beneficiary":"me","status":"snoozed","due":{"at":1799053200000}}}]}"#.utf8)
        }
    }

    @Test func webResponsePagingDatesAndDeduplication() async throws {
        let server = try Server()
        try server.addPromisePage()
        let copy = server.client()
        await copy.refresh()
        await copy.refresh()
        #expect(server.statusCalls == 1)
        #expect(server.cursors == [0, 6])
        let rows = copy.promises(openItems: [], at: server.time)
        #expect(rows.map(\.id) == ["q", "p"])
        let item = try #require(rows.last)
        #expect(item.mine && item.to == "Mina")
        #expect(rows.first?.mine == false && rows.first?.from == "Mina")
        #expect(item.title == "TitleFixture" && item.quote == "QuoteFixture")
        #expect(item.recorded == Date(timeIntervalSince1970: 1))
        #expect(item.due == Date(timeIntervalSince1970: 1799074800))
        #expect(copy.promises(openItems: ["  deliverFixture\n"], at: server.time).map(\.id) == ["q"])
        let first = try #require(rows.first)
        #expect(!first.dueNow(server.time.addingTimeInterval(-86401)))
        #expect(first.dueNow(server.time.addingTimeInterval(7 * 86400 + 3600)))
        #expect(copy.promises(openItems: [], at: .distantPast).isEmpty)
        #expect(copy.promises(openItems: [], all: true, at: .distantPast).count == 2)
        server.pages[7] = Data(#"{"change":8,"more":false,"records":[{"id":"p","kind":"promise","revision":3,"deleted":true}]}"#.utf8)
        server.time.addTimeInterval(61)
        await copy.refresh()
        #expect(copy.promises(openItems: [], all: true).map(\.id) == ["q"])
    }

    @Test func whatIsDueWithAndWithoutADate() async throws {
        let server = try Server()
        let day: Int64 = 86_400_000, now = Int64(server.time.timeIntervalSince1970) * 1000
        func row(_ id: String, _ status: String = "open", wake: Int64? = nil, due: Int64? = nil) -> [String: Any] {
            var body: [String: Any] = ["action": id, "promisor": "me", "status": status]
            if let due { body["due"] = ["at": now + due] }
            var row: [String: Any] = ["id": id, "kind": "promise", "revision": 1, "body": body]
            if let wake { row["wakeAt"] = now + wake }
            return row
        }
        let page: [String: Any] = ["change": 9, "more": false, "records": [
            row("undated, asked", wake: -1000), row("undated, later", wake: 1000), row("undated, quiet"),
            row("due soon, told", due: day - 1000), row("due later", due: day + 1000),
            row("a week late", due: -7 * day + 1000), row("long past", due: -7 * day - 1000),
            row("long past, asked", wake: -1000, due: -20 * day),
            row("tomorrow again", "snoozed", wake: day, due: 1000), row("tomorrow came", "snoozed", wake: -1000, due: 1000)
        ]]
        server.pages[0] = try JSONSerialization.data(withJSONObject: page)
        let copy = server.client()
        await copy.refresh()
        #expect(copy.promises(openItems: [], all: true).count == 10)
        let shown = copy.promises(openItems: [], all: true).filter { $0.dueNow(server.time) }.map(\.id)
        #expect(Set(shown) == ["undated, asked", "due soon, told", "a week late", "long past, asked", "tomorrow came"])
        #expect(shown.last == "undated, asked")
    }

    @Test func restartAccountEpochAndOff() async throws {
        let server = try Server()
        let first = server.client()
        await first.refresh()
        let copy = server.client()
        await copy.refresh()
        #expect(server.cursors == [0, 6])
        #expect(copy.promises(openItems: [], all: true).count == 1)
        let excluded = try server.folder.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup
        #expect(excluded == true)
        server.epoch = "two"
        server.pages[0] = nil
        await copy.refresh(force: true)
        #expect(copy.promises(openItems: [], all: true).isEmpty)
        #expect(server.cursors.last == 0)
        server.user = "B"
        await copy.refresh(force: true)
        #expect(copy.owner == "B")
        #expect(server.cursors.last == 0)
        server.epoch = ""
        await copy.refresh(force: true)
        #expect(copy.status?.on == false)
        #expect(try FileManager.default.contentsOfDirectory(atPath: server.folder.path).isEmpty)
    }

    @Test func offlineRestartOnlyRestoresTheSameCredential() async throws {
        let server = try Server()
        let original = server.client()
        await original.refresh()
        let row = try #require(original.promises(openItems: [], all: true).first)
        let id = try original.answer(row, .done)
        server.unreachable = true
        let restarted = server.client()
        await restarted.refresh()
        #expect(restarted.unavailable)
        #expect(restarted.undoIDs == [id])
        try restarted.undo(id)
        #expect(restarted.promises(openItems: [], all: true).count == 1)
        server.credential = ("local", "d1.replacement.sig")
        await restarted.refresh()
        #expect(restarted.owner == nil)
        #expect(restarted.promises(openItems: [], all: true).isEmpty)
        #expect(try FileManager.default.contentsOfDirectory(atPath: server.folder.path).isEmpty)
    }

    @Test func replacementEpochDiscardsPendingAnswersAndOpenSheets() async throws {
        let server = try Server()
        let copy = server.client()
        await copy.refresh()
        let row = try #require(copy.promises(openItems: [], all: true).first)
        try copy.answer(row, .drop)
        server.time.addTimeInterval(6)
        server.epoch = "replacement"
        await copy.refresh(force: true)
        #expect(server.answers.isEmpty)
        #expect(copy.promises(openItems: [], all: true).count == 1)
        #expect(throws: CancellationError.self) { try copy.answer(row, .done) }
    }

    @Test func lateAccountResponseIsDiscarded() async throws {
        let server = try Server()
        server.changeDuringPage = true
        let copy = server.client()
        await copy.refresh()
        #expect(copy.owner == nil)
        #expect(copy.promises(openItems: [], all: true).isEmpty)
    }

    @Test func offlineAnswersKeepIDsAndOrderThroughRestart() async throws {
        let server = try Server()
        try server.addPromisePage()
        let copy = server.client()
        await copy.refresh()
        let rows = copy.promises(openItems: [], all: true)
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = try #require(TimeZone(identifier: "Asia/Seoul"))
        let id = try copy.answer(try #require(rows.first), .snooze, calendar: calendar)
        let next = try copy.answer(try #require(rows.last), .done)
        #expect(copy.promises(openItems: [], all: true).isEmpty)
        await copy.refresh(force: true)
        #expect(server.answers.isEmpty)
        server.time.addTimeInterval(6)
        server.offline = true
        await copy.refresh(force: true)
        #expect(server.answers.count == 1)
        server.offline = false
        let restarted = server.client()
        await restarted.refresh()
        #expect(server.answers.compactMap { $0["id"] as? String } == [id, id, next])
        #expect(server.answers.first?["until"] as? Int64 == 1799107200000)
        #expect(restarted.promises(openItems: [], all: true).isEmpty)
        await restarted.refresh(force: true)
        #expect(server.answers.count == 3)
    }

    @Test func undoAndRefusalBringRowsBack() async throws {
        let server = try Server()
        let copy = server.client()
        await copy.refresh()
        let row = try #require(copy.promises(openItems: [], all: true).first)
        let id = try copy.answer(row, .drop)
        #expect(copy.undoIDs == [id])
        try copy.undo(id)
        server.time.addTimeInterval(6)
        await copy.refresh(force: true)
        #expect(server.answers.isEmpty)
        for refusal in ["closed", "promise"] {
            server.refused = refusal
            try copy.answer(row, .done)
            server.time.addTimeInterval(6)
            await copy.refresh(force: true)
            #expect(copy.promises(openItems: [], all: true).count == 1)
        }
        await copy.refresh(force: true)
        #expect(server.answers.count == 2)
    }
}
