import ArcaVoiceKit
import SwiftUI

@MainActor @Observable
final class PhoneMemory {
    static let shared = PhoneMemory()
    let copy: MemoryCopy
    var destination: UUID?
    var focus: UUID?
    private var pendingTap: (account: String, until: Date)?

    private init() {
        #if DEBUG && targetEnvironment(simulator)
        if SidebarFixtureMode.isActive {
            let scenario = UserDefaults.standard.string(forKey: "arcaMemoryFixture")
            copy = MemoryCopy(directory: URL.temporaryDirectory.appending(path: UUID().uuidString),
                              current: { scenario == nil ? nil : ("fixture", "d1.fixture.sig") },
                              transport: { try Self.fixture($0, scenario: scenario ?? "") })
            return
        }
        #endif
        copy = MemoryCopy(current: {
            guard AccountStore.currentAccountId() == ArcaVoiceApp.activeAccountId,
                  let token = ArcaCloudAccount.storedToken else { return nil }
            return (ArcaVoiceApp.activeAccountId, token)
        })
    }

    func refresh(force: Bool = false) async {
        await copy.refresh(force: force)
        // Without a connection the saved copy opens. A tap that led nowhere must not move the app later.
        if let tap = pendingTap, !copy.refreshing || tap.until < .now {
            pendingTap = nil
            if tap.until > .now, copy.owner == tap.account {
                let id = UUID()
                focus = id
                destination = id
            }
        }
    }

    func notification(account: String, tapped: Bool) {
        if tapped { pendingTap = (account, .now.addingTimeInterval(60)) }
        Task { await refresh(force: true) }
    }

    func reset() {
        pendingTap = nil
        destination = nil
        focus = nil
        copy.reset()
    }

    #if DEBUG && targetEnvironment(simulator)
    private static func fixture(_ request: URLRequest, scenario: String) throws -> (Data, Int) {
        let now = Date.now.timeIntervalSince1970
        let count = scenario == "none" ? 0 : scenario == "five" ? 6 : 1
        let json: [String: Any]
        switch request.url?.path {
        case "/api/arca/me":
            json = ["userId": "fictional", "linked": true]
        case "/api/memory":
            if request.httpMethod == "DELETE" || scenario == "off" {
                json = ["on": false, "records": 0]
            } else {
                json = ["on": true, "epoch": "fixture", "records": count + 1, "updatedAt": Int(now * 1000)]
            }
        case "/api/memory/records":
            var records: [[String: Any]] = [
                ["kind": "person", "revision": 1, "id": "friend", "body": ["name": L("김하늘", "Hana Kim")]]
            ]
            let actions = [L("발표 자료 보내기", "Send the presentation"), L("인쇄 견적 알려 주기", "Share the printing quote"),
                           L("전시 일정 확정하기", "Confirm the exhibition dates"), L("포스터 시안 보내기", "Send the poster draft"),
                           L("리허설 시간 정하기", "Set a rehearsal time"), L("초대 명단 확인하기", "Check the guest list")]
            for index in 0..<count {
                var body: [String: Any] = [
                    "action": actions[index], "status": "open", "promisor": index.isMultiple(of: 2) ? "me" : "friend",
                    "beneficiary": index.isMultiple(of: 2) ? "friend" : "me",
                    "quote": L("발표 자료는 제가 오늘 중으로 보내 드릴게요.", "I’ll send the presentation today."),
                    "source": ["title": L("전시 준비 회의", "Exhibition planning"), "at": Int((now - 172800) * 1000)] as [String: Any],
                    "due": ["at": Int((now + Double(index + 1) * 3600) * 1000)]
                ]
                // Most real promises have no date.
                if index == 1 { body["due"] = nil }
                records.append(["kind": "promise", "revision": 1, "id": "item-\(index)", "body": body,
                                "wakeAt": Int((now - 3600) * 1000)])
            }
            json = ["change": count + 1, "more": false, "records": records]
        case "/api/memory/answers":
            let body = try JSONSerialization.jsonObject(with: request.httpBody!) as! [String: Any]
            json = ["id": body["id"]!]
        case "/api/memory/reads":
            json = ["reads": [["at": Int(now * 1000), "who": "device", "why": "phone", "count": 3] as [String: Any]]]
        case "/api/memory/export": return (Data("# Fixture".utf8), 200)
        default: throw URLError(.badURL)
        }
        return (try JSONSerialization.data(withJSONObject: json), 200)
    }
    #endif
}
