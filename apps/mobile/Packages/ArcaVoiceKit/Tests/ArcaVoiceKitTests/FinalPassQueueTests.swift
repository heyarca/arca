import Foundation
import Testing
import ArcaVoiceKit

@MainActor @Suite struct FinalPassQueueTests {
    private let queue = FinalPassQueue()
    private let day = Date(timeIntervalSince1970: 1_766_000_000)

    /// Lines a recording up and returns once it is in line or running.
    private func enter(_ id: String, _ priority: FinalPassQueue.Priority,
                       lane: FinalPassQueue.Lane = .audio) async throws -> (token: UUID, place: Task<Bool, Never>) {
        let token = UUID()
        let place = Task { await queue.acquire(id, token: token, lane: lane, priority: priority) }
        let deadline = ContinuousClock.now + .seconds(5)
        while !queue.line.contains(id), !queue.isRunning(token), ContinuousClock.now < deadline { await Task.yield() }
        try #require(queue.line.contains(id) || queue.isRunning(token))
        return (token, place)
    }

    /// A pass that never returned kept the only place, and every later
    /// recording waited behind it.
    @Test func aStuckPassCanBeWrittenOffByItsToken() async throws {
        let stuck = try await enter("stuck", .backlog(day))
        let next = try await enter("next", .backlog(day))
        #expect(queue.line == ["next"])

        queue.finish(stuck.token)
        #expect(await next.place.value)

        // The stuck pass finally returns: it must not free the new one's place.
        let third = try await enter("third", .backlog(day))
        queue.finish(stuck.token)
        queue.transcribed(stuck.token)
        #expect(queue.line == ["third"])
        queue.finish(next.token)
        #expect(await third.place.value)
    }

    @Test func newestRecordingGoesFirstWhateverOrderTheyLineUpIn() async throws {
        let running = try await enter("running", .backlog(day))
        for (id, daysAgo) in [("october", 60.0), ("today", 0), ("november", 30)] {
            _ = try await enter(id, .backlog(day - daysAgo * 86_400))
        }
        _ = try await enter("hung twice", .suspect(day + 60))
        _ = try await enter("just recorded", .now)
        _ = try await enter("recorded right after", .now)
        #expect(queue.line == ["just recorded", "recorded right after", "today", "november", "october", "hung twice"])

        queue.promote("october")
        #expect(queue.line.first == "october")
        #expect(queue.line.count == 6)
        queue.finish(running.token)
        #expect(queue.line.first == "just recorded")
    }

    /// The launch sweep: everything lines up in the store's order, oldest
    /// first, before any of it has started.
    @Test func aLaunchStartsWithTheNewestNotTheFirstListed() async throws {
        var places: [(id: String, token: UUID, place: Task<Bool, Never>)] = []
        for (id, priority) in [("hung twice", FinalPassQueue.Priority.suspect(day + 60)), ("october", .backlog(day - 5_000_000)),
                               ("november", .backlog(day - 2_000_000)), ("today", .backlog(day))] {
            let token = UUID()
            places.append((id, token, Task { await queue.acquire(id, token: token, lane: .audio, priority: priority) }))
        }
        var order: [String] = []
        for _ in places {
            let deadline = ContinuousClock.now + .seconds(5)
            while !places.contains(where: { queue.isRunning($0.token) }), ContinuousClock.now < deadline { await Task.yield() }
            let running = try #require(places.first { queue.isRunning($0.token) })
            #expect(await running.place.value)
            order.append(running.id)
            queue.finish(running.token)
        }
        #expect(order == ["today", "november", "october", "hung twice"])
    }

    @Test func writingNotesDoesNotHoldUpTheNextUpload() async throws {
        let a = try await enter("a", .now)
        let b = try await enter("b", .now)
        #expect(queue.line == ["b"])
        queue.transcribed(a.token)
        #expect(await b.place.value)

        // Two are running: one on notes, one on audio.
        queue.transcribed(b.token)
        let c = try await enter("c", .now)
        #expect(queue.line == ["c"])
        queue.finish(a.token)
        #expect(await c.place.value)
    }

    @Test func onlyNotesLeftDoesNotWaitBehindSomeoneElsesUpload() async throws {
        let upload = try await enter("three hours of audio", .backlog(day))
        _ = try await enter("another upload", .backlog(day))
        let notes = try await enter("notes only", .backlog(day - 86_400), lane: .notes)
        #expect(await notes.place.value)
        #expect(queue.isRunning(upload.token))
        #expect(queue.line == ["another upload"])
    }

    @Test func aCancelledPassLeavesTheLine() async throws {
        let running = try await enter("running", .now)
        let cancelled = try await enter("cancelled", .now)
        let next = try await enter("next", .now)
        cancelled.place.cancel()
        #expect(await cancelled.place.value == false)
        #expect(queue.line == ["next"])
        queue.finish(running.token)
        #expect(await next.place.value)
    }

    @Test func aRecordingThatNeverGetsAnywhereIsSuspectAfterTwoTries() throws {
        let suite = "arca-unfinished-\(UUID().uuidString)"
        let defaults = try #require(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }

        UnfinishedPasses(defaults: defaults).began("hangs")
        #expect(!UnfinishedPasses(defaults: defaults).isSuspect("hangs"))
        // The next launch.
        UnfinishedPasses(defaults: defaults).began("hangs")
        UnfinishedPasses(defaults: defaults).began("fine")
        #expect(UnfinishedPasses(defaults: defaults).isSuspect("hangs"))
        #expect(!UnfinishedPasses(defaults: defaults).isSuspect("fine"))

        UnfinishedPasses(defaults: defaults).clear("hangs")
        #expect(!UnfinishedPasses(defaults: defaults).isSuspect("hangs"))
    }
}
