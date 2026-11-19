import Foundation
import Testing
@testable import ArcaVoiceCore

struct ArcaCloudProofTransportTests {
    private static let host = "arca-the-zone-bio.vercel.app"
    private static let proof = "d1.install.synthetic-signature"

    private static func request(_ value: String, method: String = "POST") throws -> URLRequest {
        var request = URLRequest(url: try #require(URL(string: value)))
        request.httpMethod = method
        request.setValue("synthetic-invite", forHTTPHeaderField: "x-api-key")
        return request
    }

    @Test func proofOnlyAttachesToExactFirstPartyRoute() throws {
        let request = try Self.request("https://\(Self.host)/api/arca/cloud/messages")
        let result = try ArcaCloudProofTransport.authorized(request, scope: .messages, proof: Self.proof)
        let authorized = try #require(result)
        #expect(authorized.value(forHTTPHeaderField: "Authorization") == "Bearer \(Self.proof)")
        #expect(authorized.value(forHTTPHeaderField: "x-api-key") == "synthetic-invite")
        #expect(request.value(forHTTPHeaderField: "Authorization") == nil)
        #expect(try ArcaCloudProofTransport.authorized(request, scope: .enroll, proof: Self.proof) == nil)
        #expect(try ArcaCloudProofTransport.authorized(request, scope: .messages, proof: nil) == nil)
    }

    @Test(arguments: [
        "http://arca-the-zone-bio.vercel.app/api/arca/transcribe",
        "https://arca-the-zone-bio.vercel.app.example.test/api/arca/transcribe",
        "https://arca-the-zone-bio.vercel.app:8443/api/arca/transcribe",
        "https://user@arca-the-zone-bio.vercel.app/api/arca/transcribe",
        "https://arca-the-zone-bio.vercel.app/api/arca/transcribe?anything",
        "https://arca-the-zone-bio.vercel.app/api/arca/transcribe#anything",
        "https://arca-the-zone-bio.vercel.app/api/arca/transcribe/anything",
    ]) func rejectsOtherOriginsAndPaths(url: String) throws {
        let request = try Self.request(url)
        #expect(try ArcaCloudProofTransport.authorized(request, scope: .transcribe, proof: Self.proof) == nil)
    }

    @Test func authorizationTransportRefusesRedirects() async throws {
        let request = try Self.request("https://\(Self.host)/api/arca/cloud/enroll")
        let redirect = try Self.request("https://other.example.test/")
        let destination = try #require(redirect.url)
        let origin = try #require(request.url)
        let response = try #require(HTTPURLResponse(url: origin, statusCode: 307,
                                                    httpVersion: nil, headerFields: ["Location": destination.absoluteString]))
        let session = URLSession(configuration: .ephemeral)
        let task = session.dataTask(with: request)
        defer { task.cancel(); session.invalidateAndCancel() }
        let result = await ConnectTransport.NoRedirects().urlSession(session, task: task,
                                                                     willPerformHTTPRedirection: response, newRequest: redirect)
        #expect(result == nil)
    }
}
