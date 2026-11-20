#if os(iOS)
import AuthenticationServices
import SwiftUI
import UIKit
import ArcaVoiceKit

@MainActor
enum AppleSignIn {
    static func challenge(device: String) async -> String? {
        var request = URLRequest(url: ArcaConfig.cloudEndpoint("api/arca/auth/apple/challenge"))
        request.httpMethod = "POST"
        request.setValue(device, forHTTPHeaderField: "x-arca-device")
        return await response(to: request)?["nonce"] as? String
    }

    static func finish(_ credential: ASAuthorizationAppleIDCredential, device: String, nonce: String) async -> String? {
        guard let tokenData = credential.identityToken,
              let identityToken = String(data: tokenData, encoding: .utf8) else { return nil }
        var request = URLRequest(url: ArcaConfig.cloudEndpoint("api/arca/auth/apple"))
        request.httpMethod = "POST"
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try? JSONSerialization.data(withJSONObject: ["identityToken": identityToken, "device": device, "nonce": nonce])
        guard let email = await response(to: request)?["email"] as? String, !email.isEmpty else { return nil }
        AccountDefaults.set(email, for: "cloudAccountEmail")
        let name = [credential.fullName?.givenName, credential.fullName?.familyName]
            .compactMap { $0 }.joined(separator: " ")
        if !name.isEmpty { AccountDefaults.set(name, for: "cloudAccountName") }
        Analytics.signedIn(email: email)
        BrainClient.track("account_linked")
        NotificationCenter.default.post(name: .arcaCloudLinked, object: nil)
        return email
    }

    private static func response(to request: URLRequest) async -> [String: Any]? {
        guard let (data, response) = try? await URLSession.shared.data(for: request),
              (response as? HTTPURLResponse)?.statusCode == 200 else {
            DebugTrace.log("apple sign-in: server refused")
            return nil
        }
        return try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    }
}

struct AppleSignInButton: View {
    var onDone: (String?) -> Void
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        NativeButton(style: scheme == .dark ? .white : .black, onDone: onDone)
            .id(scheme)
            .frame(height: 52)
            .clipShape(Capsule())
    }

    // The SwiftUI Apple button configures its request synchronously. Apple's UIKit
    // button lets us fetch a fresh challenge on tap before presenting the same system sheet.
    private struct NativeButton: UIViewRepresentable {
        let style: ASAuthorizationAppleIDButton.Style
        let onDone: (String?) -> Void
        @Environment(\.isEnabled) private var isEnabled

        func makeCoordinator() -> Coordinator { Coordinator(onDone: onDone) }

        func makeUIView(context: Context) -> ASAuthorizationAppleIDButton {
            let button = ASAuthorizationAppleIDButton(type: .continue, style: style)
            button.setContentHuggingPriority(.defaultLow, for: .horizontal)
            button.addTarget(context.coordinator, action: #selector(Coordinator.start), for: .touchUpInside)
            context.coordinator.button = button
            return button
        }

        func updateUIView(_ button: ASAuthorizationAppleIDButton, context: Context) {
            context.coordinator.onDone = onDone
            context.coordinator.isEnabled = isEnabled
        }
    }

    @MainActor
    private final class Coordinator: NSObject, ASAuthorizationControllerDelegate, ASAuthorizationControllerPresentationContextProviding {
        weak var button: ASAuthorizationAppleIDButton?
        var onDone: (String?) -> Void
        var isEnabled = true { didSet { refreshButton() } }
        private var working = false { didSet { refreshButton() } }
        private var controller: ASAuthorizationController?
        private var attempt: (device: String, nonce: String, anchor: ASPresentationAnchor)?

        init(onDone: @escaping (String?) -> Void) { self.onDone = onDone }

        @objc func start() {
            guard isEnabled, !working else { return }
            working = true
            Task { [weak self] in
                guard let self else { return }
                guard let device = await ArcaCloudAccount.linkCode(),
                      let nonce = await AppleSignIn.challenge(device: device),
                      let anchor = button?.window, isEnabled else {
                    complete(nil)
                    return
                }
                attempt = (device, nonce, anchor)
                let request = ASAuthorizationAppleIDProvider().createRequest()
                request.requestedScopes = [.email, .fullName]
                request.nonce = nonce
                let controller = ASAuthorizationController(authorizationRequests: [request])
                self.controller = controller
                controller.delegate = self
                controller.presentationContextProvider = self
                controller.performRequests()
            }
        }

        func presentationAnchor(for controller: ASAuthorizationController) -> ASPresentationAnchor {
            // Only the controller created for a current attempt can request presentation.
            attempt!.anchor
        }

        func authorizationController(controller: ASAuthorizationController, didCompleteWithAuthorization authorization: ASAuthorization) {
            guard let attempt, let credential = authorization.credential as? ASAuthorizationAppleIDCredential else {
                complete(nil)
                return
            }
            Task { complete(await AppleSignIn.finish(credential, device: attempt.device, nonce: attempt.nonce)) }
        }

        func authorizationController(controller: ASAuthorizationController, didCompleteWithError error: Error) {
            complete(nil)
        }

        private func refreshButton() { button?.isEnabled = isEnabled && !working }

        private func complete(_ email: String?) {
            controller = nil
            attempt = nil
            working = false
            onDone(email)
        }
    }
}
#endif
