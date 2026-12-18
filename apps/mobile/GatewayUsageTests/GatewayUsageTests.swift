import Foundation
import XCTest
import ArcaVoiceKit

final class GatewayUsageTests: XCTestCase {
    private let now = Date(timeIntervalSince1970: 2_000_000_000)

    private func fixture<T: Decodable>(_ name: String) throws -> T {
        let url = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
            .appendingPathComponent("Fixtures/\(name).json")
        return try JSONDecoder().decode(T.self, from: Data(contentsOf: url))
    }

    private func accounts(routes: String, pool: String, usage: String) throws -> [GatewayUsage.Account] {
        let decoder = JSONDecoder()
        let routing = try decoder.decode(GatewayUsage.RoutingResponse.self,
            from: Data("""
            {"settings":{"openai":\(pool)},"accounts":\(routes)}
            """.utf8))
        let response = try decoder.decode(GatewayUsage.UsageResponse.self,
            from: Data("""
            {"openai":\(usage)}
            """.utf8))
        return GatewayUsage.accounts(usage: response, routing: routing, now: now)
    }

    func testFictionalGatewayResponses() throws {
        ArcaLanguageResolver.apply(.english)
        let usage: GatewayUsage.UsageResponse = try fixture("gateway-usage")
        let routing: GatewayUsage.RoutingResponse = try fixture("gateway-routing")
        let accounts = GatewayUsage.accounts(usage: usage, routing: routing, now: now)

        // Pool order follows routing and excludes an unpooled account.
        XCTAssertEqual(accounts.map(\.id), ["maple-gpt", "cedar-gpt", "birch-gpt", "fir-gpt",
                                            "alder-claude", "pine-claude", "ash-claude", "elm-claude"])
        let byID = Dictionary(uniqueKeysWithValues: accounts.map { ($0.id, $0) })

        XCTAssertEqual(byID["cedar-gpt"]?.sevenDay?.util, 0.02) // Provider alias and annotation drift.
        XCTAssertEqual(byID["fir-gpt"]?.fiveHour?.util, 0.16) // Annotation drift alone.
        XCTAssertEqual(byID["alder-claude"]?.freshness, .missing) // Rename without a stable ID.
        XCTAssertNil(byID["alder-claude"]?.sevenDay)
        XCTAssertEqual(accounts.filter(\.needsReauth).map(\.id), ["birch-gpt"])
        XCTAssertEqual(accounts.filter(\.refreshFailed).map(\.id), ["cedar-gpt"])
        XCTAssertEqual(byID["birch-gpt"]?.freshness, .unknown)
        XCTAssertEqual(byID["ash-claude"]?.freshness, .stale)
        XCTAssertTrue(try XCTUnwrap(byID["ash-claude"]).isDimmed)
        XCTAssertFalse(try XCTUnwrap(byID["cedar-gpt"]).isDimmed)

        let gpt = try XCTUnwrap(GatewayUsage.roomiest(accounts.filter { $0.provider == .openai }))
        XCTAssertEqual(gpt.id, "cedar-gpt") // Refresh failure alone does not disqualify the account.
        XCTAssertEqual(GatewayUsage.usageLine(gpt), "7d 2%")
        XCTAssertEqual(GatewayUsage.remaining(until: gpt.sevenDay?.reset, now: now), "2d")
        let fir = try XCTUnwrap(byID["fir-gpt"])
        XCTAssertEqual(GatewayUsage.usageLine(fir), "7d 12% · 5h 16%")
        XCTAssertEqual(GatewayUsage.remaining(until: fir.sevenDay?.reset, now: now), "6d 20h")
        XCTAssertEqual(GatewayUsage.shortLabel(usage.openai[3].label), "Fir Reserve GPT")
        let claude = try XCTUnwrap(GatewayUsage.roomiest(accounts.filter { $0.provider == .anthropic }))
        XCTAssertEqual(claude.id, "pine-claude")
        XCTAssertEqual(GatewayUsage.resetLine(claude, now: now), "resets in 13h")
    }

    func testResetCopyRequiresAllReportedWindowsToHaveRolledOver() throws {
        ArcaLanguageResolver.apply(.english)
        let accounts = try accounts(routes: """
            [{"id":"past","label":"Sample Past","provider":"openai"},
             {"id":"empty","label":"Sample Empty","provider":"openai"},
             {"id":"partial","label":"Sample Partial","provider":"openai"}]
            """, pool: #"["past","empty","partial"]"#, usage: """
            [{"label":"Sample Past","status":"stale","seven_day":{"util":0.77,"reset":2000000000}},
             {"label":"Sample Empty","status":"unknown"},
             {"label":"Sample Partial","status":"stale","seven_day":{"util":0.54,"reset":1999999999},
              "five_hour":{"util":null,"reset":null}}]
            """)
        XCTAssertEqual(accounts.map(GatewayUsage.usageLine), ["No use since reset", "No usage yet", "No usage yet"])
        XCTAssertEqual(accounts.map { GatewayUsage.resetLine($0, now: now) }, [nil, nil, nil])
        XCTAssertNil(accounts.first?.sevenDay?.util)
    }

    func testOverlappingNamesAndUnmatchedFinalRowsAreNotGuessed() throws {
        let accounts = try accounts(routes: """
            [{"id":"overlap","label":"Sample North GPT","provider":"openai"},
             {"id":"unrelated","label":"Harbor GPT","provider":"openai"}]
            """, pool: #"["overlap","unrelated"]"#, usage: """
            [{"label":"Sample South Codex","status":"fresh","seven_day":{"util":0.22}},
             {"label":"Marsh GPT","status":"fresh","seven_day":{"util":0.33}}]
            """)
        XCTAssertEqual(accounts.map(\.freshness), [.missing, .missing])
        XCTAssertTrue(accounts.allSatisfy { $0.sevenDay == nil })
    }

    func testDuplicateLabelsAndRowsStayUnassignedAfterAnExactIDMatch() throws {
        let accounts = try accounts(routes: """
            [{"id":"first","label":"Shared GPT","provider":"openai"},
             {"id":"second","label":"Shared Codex","provider":"openai"},
             {"id":"duplicate","label":"Duplicate GPT","provider":"openai"},
             {"id":"wrong-id","label":"Not Mine GPT","provider":"openai"}]
            """, pool: #"["first","second","duplicate","wrong-id"]"#, usage: """
            [{"id":"first","label":"Renamed GPT","status":"fresh","seven_day":{"util":0.11}},
             {"label":"Shared Codex","status":"fresh","seven_day":{"util":0.22}},
             {"label":"Duplicate GPT","status":"fresh","seven_day":{"util":0.33}},
             {"label":"Duplicate Codex","status":"fresh","seven_day":{"util":0.44}},
             {"id":"not-in-routing","label":"Not Mine GPT","status":"fresh","seven_day":{"util":0.55}},
             {"label":"Not Mine Codex","status":"fresh","seven_day":{"util":0.66}}]
            """)
        XCTAssertEqual(accounts.map(\.freshness), [.fresh, .missing, .missing, .missing])
        XCTAssertEqual(accounts.map { $0.sevenDay?.util }, [0.11, nil, nil, nil])
    }

    func testHealthyEmptyPoolIsDistinctFromLoadingAndOffline() throws {
        ArcaLanguageResolver.apply(.english)
        let route = #"[{"id":"sample","label":"Sample GPT","provider":"openai","configured":true}]"#
        let unpooled = try accounts(routes: route, pool: "[]", usage: "[]")
        let pooled = try accounts(routes: route, pool: #"["sample"]"#, usage: "[]")
        XCTAssertTrue(unpooled.isEmpty)
        XCTAssertEqual(GatewayUsage.Snapshot.accounts(unpooled, updatedAt: now).statusText, "No pooled accounts")
        XCTAssertEqual(GatewayUsage.Snapshot.loading.statusText, "Checking gateway")
        XCTAssertEqual(GatewayUsage.Snapshot.offline.statusText, "Gateway offline")
        XCTAssertNil(GatewayUsage.Snapshot.accounts(pooled, updatedAt: now).statusText)
        XCTAssertEqual(pooled.first?.freshness, .missing)
    }

    func testSubminuteResetIsUpcomingUntilItActuallyRollsOver() throws {
        ArcaLanguageResolver.apply(.english)
        let route = #"[{"id":"sample","label":"Sample GPT","provider":"openai"}]"#
        let rows = #"[{"label":"Sample GPT","status":"fresh","seven_day":{"util":0.37,"reset":2000000030}}]"#
        let account = try XCTUnwrap(accounts(routes: route, pool: #"["sample"]"#, usage: rows).first)
        XCTAssertEqual(account.freshness, .fresh)
        XCTAssertEqual(GatewayUsage.usageLine(account), "7d 37%")
        XCTAssertEqual(GatewayUsage.resetLine(account, now: now), "resets in <1m")
        XCTAssertEqual(GatewayUsage.resetLine(account, now: now.addingTimeInterval(-30)), "resets in 1m")
        XCTAssertNil(GatewayUsage.resetLine(account, now: now.addingTimeInterval(30)))
    }

    func testUnrecognizableUsagePayloadFailsDecoding() {
        XCTAssertThrowsError(try JSONDecoder().decode(GatewayUsage.UsageResponse.self, from: Data("{}".utf8)))
    }

    func testUnreachableGatewayIsOfflineNotLocalEstimate() async {
        let snapshot = await GatewayUsage.load(baseURL: URL(string: "http://127.0.0.1:9")!)
        XCTAssertEqual(snapshot, .offline)
    }
}
