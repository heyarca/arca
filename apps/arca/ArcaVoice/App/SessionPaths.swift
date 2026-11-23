import Foundation
import ArcaVoiceKit

enum SessionPaths {
    /// 테스트 빌드(ARCA Test)는 본편 데이터를 절대 건드리지 않도록
    /// Application Support 하위 폴더를 통째로 분리한다.
    static var rootFolderName: String { ArcaEdition.dataFolderName }

    #if DEBUG && os(iOS) && targetEnvironment(simulator)
    private static let fixtureSessionsRoot = FileManager.default.temporaryDirectory
        .appendingPathComponent("arca-ui-fixture-audio-\(UUID().uuidString)", isDirectory: true)
    #endif

    static var sessionsRoot: URL {
        #if DEBUG && os(iOS) && targetEnvironment(simulator)
        if SidebarFixtureMode.isActive,
           ProcessInfo.processInfo.arguments.contains("-arcaFixtureZeroByteRecording") {
            return fixtureSessionsRoot
        }
        #endif
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let accountId = AccountStore.currentAccountId()
        if AccountStore.isDefault(accountId) {
            return base.appendingPathComponent("\(rootFolderName)/sessions", isDirectory: true)
        }
        return base
            .appendingPathComponent(rootFolderName, isDirectory: true)
            .appendingPathComponent("accounts", isDirectory: true)
            .appendingPathComponent(accountId, isDirectory: true)
            .appendingPathComponent("sessions", isDirectory: true)
    }

    static func directory(for name: String) -> URL {
        sessionsRoot.appendingPathComponent(name, isDirectory: true)
    }

    static func resolve(relativePath: String) -> URL {
        sessionsRoot.appendingPathComponent(relativePath)
    }
}
