import Foundation
import SwiftData
import Testing
@testable import ArcaVoiceKit
@testable import Intelligence
@testable import Store

/// "Approve and send" must reach people at most once per meeting, never on
/// its own, and only to addresses the user chose.
@Suite @MainActor struct MeetingShareTests {
    private func makeContext() throws -> ModelContext {
        let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
                             SpeakerRecord.self, SessionNote.self])
        let container = try ModelContainer(
            for: schema, configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
        return ModelContext(container)
    }

    private struct Boom: Error {}
    private let key = "uid-1#abcd"

    private func send(_ note: SessionNote, _ recipients: [String], slack channel: String? = nil,
                      email: @escaping (String) async throws -> String? = { "msg-\($0)" },
                      slack: ((String) async throws -> String?)? = nil,
                      relay: MeetingShare.RelayGate? = nil,
                      persist: @escaping () throws -> Void = {}) async -> MeetingShare.Outcome {
        await MeetingShare.approveAndSend(note: note, key: key, recipients: recipients, slackChannel: channel,
                                          email: email, slack: slack, relay: relay, persist: persist)
    }

    // MARK: P1-5 prefill

    @Test func prefillChecksOnlyOwnerAndConfirmedAndLeavesSuggestionsUnchecked() {
        let list = MeetingShare.recipientCandidates(
            owner: "me@example.com",
            confirmed: ["typed@example.com"],
            suggested: ["Kim@Example.com", nil, "  kim@example.com ", "ME@example.com", "not-an-email",
                        "", "TYPED@example.com", "invitee@example.com"])
        #expect(list.map(\.email) == ["me@example.com", "typed@example.com", "Kim@Example.com", "invitee@example.com"])
        #expect(list.filter(\.preselected).map(\.email) == ["me@example.com", "typed@example.com"])
        #expect(list.first { $0.email == "typed@example.com" }?.source == .confirmed)
        #expect(MeetingShare.recipientCandidates(owner: nil, confirmed: [], suggested: []).isEmpty)
    }

    @Test func macRememberedNameMatchIsNeverPreselected() {
        #if os(macOS)
        let options = MeetingEmailRecipient.options(
            planned: [], remembered: [MeetingParticipant(name: "Rowan", email: "rowan@example.com")],
            fallback: "", fallbackName: "Default")
        #expect(options.map(\.email) == ["rowan@example.com"])
        #expect(options.allSatisfy { !$0.isInitiallySelected })
        #endif
    }

    @Test func missingGmailProducesASafeFailureAndAllowsRetry() async {
        let body = """
        {"error":{"message":"No connected account found for user ID fixture-user toolkit gmail",
        "slug":"ActionExecute_ConnectedAccountNotFound"}}
        """
        let error = ComposioEmailSender.EmailError.gmailToolHTTP(status: 404, body: body)
        let unrelated = ComposioEmailSender.EmailError.gmailToolHTTP(status: 404, body: "{}")
        guard case .gmailNotConnected = error else {
            Issue.record("Expected the Gmail connection error")
            return
        }
        guard case .http(404, _) = unrelated else {
            Issue.record("An unrelated 404 must remain a generic transport error")
            return
        }
        let note = SessionNote()
        let outcome = await send(note, ["reader@example.com"], email: { _ in throw error })
        #expect(outcome.failed.count == 1)
        #expect(outcome.failed.first?.error == error.localizedDescription)
        #expect(outcome.failed.first?.error?.contains("fixture-user") == false)
        #expect(note.sharedAt != nil)
        let retry = await MeetingShare.resend(note: note, target: "reader@example.com", acceptDuplicateRisk: false,
                                             email: { _ in "retry-receipt" }, slack: nil, persist: {})
        #expect(retry.sent.count == 1)
    }

    // MARK: P1-6 validation

    @Test func recipientsWithCRLFOrDisplayNamesOrListsAreRejected() async {
        for bad in ["a@example.com\r\nBcc: x@evil.com", "a@example.com\n", "a@exa\u{0}mple.com",
                    "Kim <kim@example.com>", "a@example.com, b@example.com", "a@@example.com",
                    "a b@example.com", "a@localhost", "\t@example.com", "a@example.com\u{85}"] {
            #expect(!MeetingShare.isPlainAddress(bad), "\(bad.debugDescription)")
            var sends = 0
            let note = SessionNote()
            let outcome = await send(note, ["ok@example.com", bad], email: { _ in sends += 1; return nil })
            #expect(outcome.blocked != nil)
            #expect(sends == 0)
            #expect(note.sharedAt == nil)
        }
        #expect(MeetingShare.isPlainAddress("first.last+tag@sub.example.co.kr"))
        #expect(MeetingShare.cleanAddress("  me@example.com ") == "me@example.com")
    }

    @Test func emailSenderBoundaryRejectsHeaderInjection() async {
        let sender = ComposioEmailSender(sendHandler: { _, _, _ in Issue.record("reached the transport") })
        let notes = MeetingNotes(title: "t", summaryMarkdown: "s")
        await #expect(throws: ComposioEmailSender.EmailError.self) {
            try await sender.sendSummaryWithReceipt(to: "a@example.com\r\nBcc: x@evil.com",
                                                    sessionTitle: "t", notes: notes, date: .now)
        }
        await #expect(throws: ComposioEmailSender.EmailError.self) {
            try await sender.send(to: "Kim <kim@example.com>", subject: "s", htmlBody: "b")
        }
    }

    // MARK: once only

    @Test func secondApprovalNeverSendsAgain() async {
        let note = SessionNote()
        var sends: [String] = []
        var saves = 0
        var sentAtFirstSave: Date?
        let first = await send(note, ["a@example.com", "A@example.com", "b@example.com"], slack: "#team",
                               email: { sends.append($0); return "msg-\($0)" },
                               slack: { sends.append($0); return "ts-1" },
                               persist: { saves += 1; if saves == 1 { sentAtFirstSave = note.sharedAt } })
        #expect(first.sent.map(\.target) == ["a@example.com", "b@example.com", "#team"])
        #expect(note.sharedTo == "a@example.com, b@example.com")
        #expect(note.sharedSlackChannel == "#team")
        let ledger = try? #require(MeetingShare.Ledger.decode(note.sharedReceipts))
        #expect(ledger?.key == key)
        #expect(ledger?.targets.map(\.state) == [.sent, .sent, .sent])
        #expect(ledger?.targets.last?.receipt == "ts-1")
        // The claim is saved before the first send goes out.
        #expect(sentAtFirstSave != nil)

        let again = await send(note, ["a@example.com"], email: { sends.append($0); return nil })
        #expect(again.alreadySent)
        #expect(sends == ["a@example.com", "b@example.com", "#team"])
    }

    @Test func legacyAutoEmailCountsAsSent() async {
        let note = SessionNote()
        note.summaryEmailedAt = Date(timeIntervalSince1970: 5)
        var sends = 0
        let outcome = await send(note, ["a@example.com"], email: { _ in sends += 1; return nil })
        #expect(outcome.alreadySent && sends == 0)
        #expect(MeetingShare.sentDate(of: note) == Date(timeIntervalSince1970: 5))
    }

    @Test func idempotencyKeyIsStablePerMeetingAndContent() {
        let notes = MeetingNotes(title: "A", summaryMarkdown: "s")
        let a = MeetingShare.idempotencyKey(uid: "u1", title: "t", notes: notes)
        #expect(a == MeetingShare.idempotencyKey(uid: "u1", title: "t", notes: notes))
        #expect(a.hasPrefix("u1#"))
        #expect(a != MeetingShare.idempotencyKey(uid: "u2", title: "t", notes: notes))
        #expect(a != MeetingShare.idempotencyKey(uid: "u1", title: "t",
                                                notes: MeetingNotes(title: "A", summaryMarkdown: "edited")))
    }

    // MARK: P1-4 unknown vs failed

    @Test func definiteFailuresRetainTheClaimAndAllowExplicitRetry() async {
        let note = SessionNote()
        let outcome = await send(note, ["a@example.com"],
                                 email: { _ in throw ComposioEmailSender.EmailError.http(401, "auth") })
        #expect(outcome.failed.count == 1 && outcome.unknown.isEmpty)
        #expect(note.sharedAt != nil)
        #expect(MeetingShare.Ledger.decode(note.sharedReceipts)?.targets.first?.state == .failed)
        let retried = await MeetingShare.resend(note: note, target: "a@example.com", acceptDuplicateRisk: false,
                                               email: { _ in "synthetic" }, slack: nil, persist: {})
        #expect(retried.sent.count == 1)
    }

    @Test func ambiguousNetworkErrorKeepsTheClaimAndIsNeverAutoResent() async {
        let note = SessionNote()
        var sends = 0
        let outcome = await send(note, ["a@example.com"], email: { _ in
            sends += 1
            throw URLError(.networkConnectionLost)
        })
        #expect(outcome.unknown.map(\.target) == ["a@example.com"])
        #expect(note.sharedAt != nil, "a maybe-delivered send must hold the claim")
        #expect(MeetingShare.Ledger.decode(note.sharedReceipts)?.targets.first?.state == .unknown)

        // A second approve does nothing.
        let again = await send(note, ["a@example.com"], email: { _ in sends += 1; return nil })
        #expect(again.alreadySent && sends == 1)

        // A resend without acknowledging the duplicate risk is refused.
        let refused = await MeetingShare.resend(note: note, target: "a@example.com", acceptDuplicateRisk: false,
                                                email: { _ in sends += 1; return nil }, slack: nil, persist: {})
        #expect(refused.blocked != nil && sends == 1)

        // Explicit, acknowledged resend goes once and records the receipt.
        let manual = await MeetingShare.resend(note: note, target: "A@example.com", acceptDuplicateRisk: true,
                                               email: { _ in sends += 1; return "msg-2" }, slack: nil, persist: {})
        #expect(manual.sent.count == 1 && sends == 2)
        #expect(note.sharedTo == "a@example.com")
        #expect(MeetingShare.Ledger.decode(note.sharedReceipts)?.targets.first?.receipt == "msg-2")
    }

    @Test func definiteFailureOfAnExplicitRetryDoesNotEraseAnEarlierUncertainSend() async {
        let note = SessionNote()
        _ = await send(note, ["a@example.com"], email: { _ in throw URLError(.networkConnectionLost) })
        let retried = await MeetingShare.resend(note: note, target: "a@example.com", acceptDuplicateRisk: true,
                                               email: { _ in throw MeetingShare.SendRefused("not connected") },
                                               slack: nil, persist: {})
        #expect(retried.unknown.count == 1)
        let blocked = await MeetingShare.resend(note: note, target: "a@example.com", acceptDuplicateRisk: false,
                                               email: { _ in Issue.record("Unconfirmed duplicate attempt"); return nil },
                                               slack: nil, persist: {})
        #expect(blocked.blocked != nil)
    }

    @Test func interruptedPendingReadsBackAsUnknown() {
        let ledger = MeetingShare.Ledger(key: "k", targets: [.init(kind: .gmail, address: "a@example.com", state: .pending)])
        #expect(ledger.settlingPending().targets.first?.state == .unknown)
    }

    @Test func saveFailuresAreSurfaced() async {
        struct DiskFull: Error {}
        var sends = 0
        let noClaim = await send(SessionNote(), ["a@example.com"], email: { _ in sends += 1; return nil },
                                 persist: { throw DiskFull() })
        #expect(noClaim.blocked != nil && sends == 0, "no send without a saved claim")

        var saves = 0
        let late = await send(SessionNote(), ["a@example.com"], email: { _ in sends += 1; return nil },
                              persist: { saves += 1; if saves > 1 { throw DiskFull() } })
        #expect(sends == 1)
        #expect(late.saveError != nil)
    }

    // MARK: P0-2 relay claim

    @Test func relayAlreadySharedBlocksTheSend() async {
        let note = SessionNote()
        var sends = 0
        var pushed = false
        let remoteLedger = MeetingShare.Ledger(key: key, targets: [.init(kind: .gmail, address: "x@example.com", state: .sent)])
        let gate = MeetingShare.RelayGate(
            latest: { .init(sharedAt: Date(timeIntervalSince1970: 9), sharedTo: "x@example.com",
                            sharedReceipts: remoteLedger.encoded()) },
            pushClaim: { pushed = true })
        let outcome = await send(note, ["a@example.com"], email: { _ in sends += 1; return nil }, relay: gate)
        #expect(outcome.alreadySent)
        #expect(sends == 0 && !pushed)
        #expect(note.sharedAt == Date(timeIntervalSince1970: 9))
        #expect(note.sharedTo == "x@example.com")
    }

    @Test func claimIsPushedBeforeComposioAndAConflictStopsTheSend() async {
        var events: [String] = []
        let note = SessionNote()
        let gate = MeetingShare.RelayGate(
            latest: { events.append("pull"); return .init(sharedAt: nil) },
            pushClaim: {
                events.append("push:\(note.sharedAt != nil):\(MeetingShare.Ledger.decode(note.sharedReceipts)?.targets.first?.state.rawValue ?? "-")")
            })
        _ = await send(note, ["a@example.com"], email: { events.append("send:\($0)"); return nil }, relay: gate)
        #expect(events == ["pull", "push:true:pending", "send:a@example.com"])

        var sends = 0
        let racing = SessionNote()
        let conflict = MeetingShare.RelayGate(latest: { nil }, pushClaim: { throw GitHubRelay.RelayError.conflict })
        let blocked = await send(racing, ["a@example.com"], email: { _ in sends += 1; return nil }, relay: conflict)
        #expect(blocked.blocked != nil && sends == 0)
        #expect(racing.sharedNeedsReconciliation)
        let refused = await MeetingShare.resend(note: racing, target: "a@example.com", acceptDuplicateRisk: true,
                                               email: { _ in sends += 1; return nil }, slack: nil, persist: {})
        #expect(refused.blocked != nil && sends == 0)

        let offline = MeetingShare.RelayGate(latest: { throw URLError(.notConnectedToInternet) }, pushClaim: {})
        let unreachable = await send(SessionNote(), ["a@example.com"], email: { _ in sends += 1; return nil }, relay: offline)
        #expect(unreachable.blocked != nil && sends == 0)
    }

    @Test func desktopShareFixturesDecodeAndNeverEraseEvidence() throws {
        let url = try #require(Bundle.module.url(forResource: "share-wire", withExtension: "json", subdirectory: "NotesShare"))
        let data = try Data(contentsOf: url)
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .millisecondsSince1970
        let fixtures = try decoder.decode([String: SessionWire].self, from: data)
        let numeric = try #require(fixtures["numeric"])
        let legacy = try #require(fixtures["legacyISO"])
        let malformed = try #require(fixtures["malformedMarker"])
        let omitted = try #require(fixtures["omitted"])
        #expect(numeric.sharedAt == legacy.sharedAt)
        #expect(malformed.sharedAt != nil && malformed.sharedNeedsReconciliation == true)
        #expect(omitted.sharedAt == nil)
        let session = RecordingSession(title: "Replica", source: .shared)
        #expect(numeric.adoptShare(into: session))
        #expect(!omitted.adoptShare(into: session))
        #expect(!legacy.adoptShare(into: session))
        let targets = try #require(MeetingShare.Ledger.decode(session.note?.sharedReceipts)?.targets)
        #expect(targets.map(\.state) == [.sent, .unknown])
        #expect(targets.first?.receipt == "synthetic-receipt")
        #expect(malformed.adoptShare(into: session))
        #expect(session.note?.sharedNeedsReconciliation == true)
        #expect(session.note?.sharedAt == numeric.sharedAt)
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .millisecondsSince1970
        let encoded = try #require(JSONSerialization.jsonObject(with: encoder.encode(numeric)) as? [String: Any])
        #expect((encoded["sharedAt"] as? Double)?.rounded() == 1_796_346_123_123)
    }

    @Test func sentFlagAndLedgerCrossTheRelayAndAreNeverUndone() throws {
        let context = try makeContext()
        let phone = RecordingSession(title: "회의", source: .voiceMemo, directoryName: "uid-share")
        phone.state = .ready
        phone.note = SessionNote()
        phone.note?.summaryMarkdown = "요약"
        phone.note?.sharedAt = Date(timeIntervalSince1970: 1_000)
        phone.note?.sharedTo = "me@example.com"
        phone.note?.sharedReceipts = MeetingShare.Ledger(key: "k", targets: [
            .init(kind: .gmail, address: "me@example.com", state: .sent, receipt: "msg 1"),
            .init(kind: .gmail, address: "b@example.com", state: .unknown),
        ]).encoded()
        context.insert(phone)
        let wire = try #require(SessionWire.forFinishedSession(phone))
        #expect(wire.sharedReceipts == phone.note?.sharedReceipts)

        // The Mac's copy is newer but hasn't heard about the send.
        let mac = RecordingSession(title: "회의", source: .voiceMemo, directoryName: "uid-share-mac")
        mac.note = SessionNote()
        mac.touch()
        #expect(wire.adoptShare(into: mac))
        #expect(mac.note?.sharedTo == "me@example.com")
        #expect(MeetingShare.Ledger.decode(mac.note?.sharedReceipts)?.targets.count == 2)

        // The phone later learns b@ went through; the Mac merges that in.
        var resolved = wire
        resolved.sharedReceipts = MeetingShare.Ledger(key: "k", targets: [
            .init(kind: .gmail, address: "b@example.com", state: .sent, receipt: "msg 2"),
        ]).encoded()
        #expect(resolved.adoptShare(into: mac))
        #expect(mac.note?.sharedTo == "me@example.com, b@example.com")

        // A newer payload without the flag must not clear it.
        var stale = SessionWire(mac)
        stale.sharedAt = nil
        stale.sharedTo = nil
        stale.sharedReceipts = nil
        stale.updatedAt = .distantFuture
        stale.apply(to: phone, context: context)
        #expect(phone.note?.sharedAt == Date(timeIntervalSince1970: 1_000))

        // Old payloads without the keys still decode.
        let encoded = try JSONEncoder().encode(wire)
        var json = try #require(JSONSerialization.jsonObject(with: encoded) as? [String: Any])
        json["sharedAt"] = nil; json["sharedTo"] = nil; json["sharedSlackChannel"] = nil; json["sharedReceipts"] = nil
        let legacy = try JSONDecoder().decode(SessionWire.self, from: JSONSerialization.data(withJSONObject: json))
        #expect(legacy.sharedAt == nil)
    }

    // MARK: P2-7 deep links

    @Test func deepLinksOpenTheActualProfileSubScreen() {
        #expect(PhoneRoute.resolve("insights") == .tab(.actions))
        #expect(PhoneRoute.resolve("world") == .world)
        #expect(PhoneRoute.resolve("connect") == .tab(.connect))
        #expect(PhoneRoute.resolve("profile") == .settings)
        #expect(PhoneRoute.resolve("settings") == .settings)
        #expect(PhoneRoute.resolve("tasks") == .tab(.actions))
        #expect(PhoneRoute.resolve("library") == .tab(.memory))
        #expect(PhoneRoute.resolve("nope") == .tab(.chat))
    }
}
