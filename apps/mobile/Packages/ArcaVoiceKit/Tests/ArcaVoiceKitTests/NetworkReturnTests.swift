import Testing
@testable import ArcaVoiceCore

@Suite struct NetworkReturnTests {
    private func run(_ updates: [Bool]) -> [Bool] {
        var path = NetworkReturn()
        return updates.map { path.update(satisfied: $0) }
    }

    @Test func onlyAReturnFromOfflineCountsAsNetworkBack() {
        #expect(run([true, true, false, true]) == [false, false, false, true])
        #expect(run([false, true, true]) == [false, true, false])
    }
}
