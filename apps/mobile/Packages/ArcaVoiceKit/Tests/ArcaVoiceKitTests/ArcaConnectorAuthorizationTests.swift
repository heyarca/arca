import Foundation
import Testing
@testable import ArcaVoiceCore

@Suite struct ArcaConnectorAuthorizationTests {
    private let cloud = "https://arca-the-zone-bio.vercel.app/api/arca/cloud/composio"
    private let device = "synthetic-device-proof"
    private let invite = "synthetic-signed-invite"

    @Test func appOwnedProxyReceivesAccountProofNotProviderKeys() throws {
        var req = URLRequest(url: URL(string: cloud + "/connected_accounts?user_ids=placeholder")!)
        req.setValue("synthetic-local-key", forHTTPHeaderField: "x-api-key")
        let out = try ArcaConnectorAuthorization.authorize(req, device: device, invite: invite)
        #expect(out.value(forHTTPHeaderField: "x-arca-device") == device)
        #expect(out.value(forHTTPHeaderField: "x-api-key") == nil)
        req.setValue(invite, forHTTPHeaderField: "x-api-key")
        let withInvite = try ArcaConnectorAuthorization.authorize(req, device: device, invite: invite)
        #expect(withInvite.value(forHTTPHeaderField: "x-api-key") == invite)
    }

    @Test func providerRequestsKeepOnlyProviderCredential() throws {
        var req = URLRequest(url: URL(string: "https://backend.composio.dev/api/v3/tools/execute/GMAIL_GET_PROFILE")!)
        req.setValue(device, forHTTPHeaderField: "x-arca-device")
        req.setValue("Bearer synthetic-account-proof", forHTTPHeaderField: "authorization")
        req.setValue(invite, forHTTPHeaderField: "x-arca-token")
        req.setValue(invite, forHTTPHeaderField: "x-api-key")
        let tokenRequest = try ArcaConnectorAuthorization.authorize(req, device: device, invite: invite)
        for field in ["x-arca-device", "authorization", "x-arca-token", "x-api-key"] {
            #expect(tokenRequest.value(forHTTPHeaderField: field) == nil)
        }
        req.setValue("synthetic-local-key", forHTTPHeaderField: "x-api-key")
        let ownKeyRequest = try ArcaConnectorAuthorization.authorize(req, device: device, invite: invite)
        #expect(ownKeyRequest.value(forHTTPHeaderField: "x-api-key") == "synthetic-local-key")
    }

    @Test func untrustedDestinationsAreRefused() {
        for target in [
            "https://example.test/api/arca/cloud/composio/connected_accounts",
            "http://arca-the-zone-bio.vercel.app/api/arca/cloud/composio/connected_accounts",
            "https://arca-the-zone-bio.vercel.app:8443/api/arca/cloud/composio/connected_accounts",
            "https://arca-the-zone-bio.vercel.app/api/arca/cloud/composio-other/connected_accounts",
            cloud + "/tools/execute/GMAIL_GET_PROFILE%2Fextra"
        ] {
            let req = URLRequest(url: URL(string: target)!)
            #expect(throws: URLError.self) { try ArcaConnectorAuthorization.authorize(req, device: device, invite: invite) }
        }
    }

    @Test func credentialedRedirectsNeverFollow() async throws {
        let url = URL(string: cloud + "/connected_accounts")!
        let redirect = URLRequest(url: URL(string: "https://example.test")!)
        let session = URLSession(configuration: .ephemeral)
        let response = try #require(HTTPURLResponse(url: url, statusCode: 307, httpVersion: nil, headerFields: nil))
        let task = session.dataTask(with: url) // Not resumed.
        let following = await ConnectTransport.NoRedirects().urlSession(session, task: task, willPerformHTTPRedirection: response, newRequest: redirect)
        #expect(following == nil)
    }
}
