#if os(iOS)
import AuthenticationServices
import SwiftUI
import ArcaVoiceKit

/// Sign in with Apple, the equal of "Google로 계속하기" (App Review 4.8).
/// The system sheet returns an identity token; the server verifies it against
/// Apple's keys and ties this device to the account, exactly like the Google
/// callback. Apple may hide the email (private relay) — that address is the
/// account email then.
@MainActor
enum AppleSignIn {
    /// Posts the identity token; returns the account email, or nil.
    static func finish(_ result: Result<ASAuthorization, Error>) async -> String? {
        guard case .success(let auth) = result,
              let credential = auth.credential as? ASAuthorizationAppleIDCredential,
              let tokenData = credential.identityToken,
              let identityToken = String(data: tokenData, encoding: .utf8),
              let device = await ArcaCloudAccount.linkCode() else { return nil }
        var request = URLRequest(url: ArcaConfig.cloudEndpoint("api/arca/auth/apple"))
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try? JSONSerialization.data(withJSONObject: ["identityToken": identityToken, "device": device])
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200,
              let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              let email = json["email"] as? String, !email.isEmpty else {
            DebugTrace.log("apple sign-in: server refused")
            return nil
        }
        AccountDefaults.set(email, for: "cloudAccountEmail")
        let name = [credential.fullName?.givenName, credential.fullName?.familyName]
            .compactMap { $0 }.joined(separator: " ")
        if !name.isEmpty { AccountDefaults.set(name, for: "cloudAccountName") }
        Analytics.signedIn(email: email)
        BrainClient.track("account_linked")
        NotificationCenter.default.post(name: .arcaCloudLinked, object: nil)
        return email
    }
}

/// Apple's own button, same height as the Google button beside it.
struct AppleSignInButton: View {
    var onDone: (String?) -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        SignInWithAppleButton(.continue) { request in
            request.requestedScopes = [.email, .fullName]
        } onCompletion: { result in
            Task { @MainActor in onDone(await AppleSignIn.finish(result)) }
        }
        .signInWithAppleButtonStyle(scheme == .dark ? .white : .black)
        .frame(height: 52)
        .clipShape(Capsule())
    }
}
#endif
