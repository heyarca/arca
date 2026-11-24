import Foundation
import Testing
@testable import Store
@testable import Capture

struct SyncAutopilotTests {
    typealias Repo = GitHubSyncClient.Repository

    @Test func picksTheRepoOtherDevicesUse() {
        let repos = [Repo(fullName: "min/arca-sync", isPrivate: true, canPush: true),
                     Repo(fullName: "min/arca-notes", isPrivate: true, canPush: true)]
        #expect(SyncAutopilot.pickRepository(repos, expected: "MIN/arca-notes") == "min/arca-notes")
    }

    @Test func picksTheOnlyArcaRepoAndSkipsUnusableOnes() {
        let repos = [Repo(fullName: "min/arca-sync", isPrivate: true, canPush: true),
                     Repo(fullName: "min/dotfiles", isPrivate: false, canPush: true),
                     Repo(fullName: "team/arca-shared", isPrivate: true, canPush: false),
                     Repo(fullName: "min/notes", isPrivate: true, canPush: true)]
        #expect(SyncAutopilot.pickRepository(repos, expected: nil) == "min/arca-sync")
    }

    @Test func picksTheOnlyUsableRepoWhenNoneSaysArca() {
        let repos = [Repo(fullName: "min/notes", isPrivate: true, canPush: true),
                     Repo(fullName: "min/site", isPrivate: false, canPush: true)]
        #expect(SyncAutopilot.pickRepository(repos, expected: nil) == "min/notes")
    }

    @Test func asksWhenTheChoiceIsReal() {
        let two = [Repo(fullName: "min/arca-sync", isPrivate: true, canPush: true),
                   Repo(fullName: "min/arca-notes", isPrivate: true, canPush: true)]
        #expect(SyncAutopilot.pickRepository(two, expected: nil) == nil)
        let plain = [Repo(fullName: "min/a", isPrivate: true, canPush: true),
                     Repo(fullName: "min/b", isPrivate: true, canPush: true)]
        #expect(SyncAutopilot.pickRepository(plain, expected: nil) == nil)
        #expect(SyncAutopilot.pickRepository([], expected: nil) == nil)
        // An expected repo that isn't usable is not forced.
        let readOnly = [Repo(fullName: "team/arca", isPrivate: true, canPush: false)]
        #expect(SyncAutopilot.pickRepository(readOnly, expected: "team/arca") == nil)
    }

    @Test func retriesWhatWaitingCanFixWithBackoff() {
        #expect(SyncAutopilot.retryDelay(after: .offline, attempt: 1) == 2)
        #expect(SyncAutopilot.retryDelay(after: .offline, attempt: 2) == 4)
        #expect(SyncAutopilot.retryDelay(after: .server(502), attempt: 4) == 16)
        #expect(SyncAutopilot.retryDelay(after: .offline, attempt: 5) == nil, "gives up after the last attempt")
        #expect(SyncAutopilot.retryDelay(after: .server(500), attempt: 9, maxAttempts: 20) == 60, "capped")
    }

    @Test func stopsAtOnceWhenWaitingCannotHelp() {
        for error in [GitHubSyncError.tooLarge, .missingFile, .publicRepository, .readOnly, .notFound,
                      .notAvailableInThisBuild] {
            #expect(SyncAutopilot.retryDelay(after: error, attempt: 1) == nil)
        }
    }
}

struct MicInputPolicyTests {
    @Test func switchesVirtualAndBluetoothInputsToTheBuiltInMic() {
        #expect(MicInputPolicy.useBuiltInAtStart(transport: .virtual, name: "BlackHole 2ch", builtInAvailable: true))
        #expect(MicInputPolicy.useBuiltInAtStart(transport: .aggregate, name: "Aggregate Device", builtInAvailable: true))
        #expect(MicInputPolicy.useBuiltInAtStart(transport: .bluetooth, name: "AirPods Pro", builtInAvailable: true))
    }

    @Test func catchesMeetingAppDevicesByName() {
        #expect(MicInputPolicy.useBuiltInAtStart(transport: .other, name: "ZoomAudioDevice", builtInAvailable: true))
        #expect(MicInputPolicy.useBuiltInAtStart(transport: .other, name: "Microsoft Teams Audio", builtInAvailable: true))
    }

    @Test func leavesRealMicsAlone() {
        #expect(!MicInputPolicy.useBuiltInAtStart(transport: .builtIn, name: "MacBook Pro Microphone", builtInAvailable: true))
        #expect(!MicInputPolicy.useBuiltInAtStart(transport: .usb, name: "Shure MV7", builtInAvailable: true))
        #expect(!MicInputPolicy.useBuiltInAtStart(transport: .virtual, name: "BlackHole 2ch", builtInAvailable: false),
                "no built-in mic (Mac mini): nothing to switch to")
    }

    @Test func flatInputSwitchesOnceThenTellsThePerson() {
        #expect(MicInputPolicy.onSilence(silentSeconds: 3, alreadyBuiltIn: false, builtInAvailable: true) == .keepListening)
        #expect(MicInputPolicy.onSilence(silentSeconds: 6, alreadyBuiltIn: false, builtInAvailable: true) == .switchToBuiltIn)
        #expect(MicInputPolicy.onSilence(silentSeconds: 6, alreadyBuiltIn: true, builtInAvailable: true) == .tellPerson)
        #expect(MicInputPolicy.onSilence(silentSeconds: 6, alreadyBuiltIn: false, builtInAvailable: false) == .tellPerson)
    }
}
