import Foundation

/// Turns the errors ARCA actually hits into one sentence about what happened
/// and one about what to do — in the user's language. A raw provider JSON
/// blob ("Your credit balance is too low…", `invalid x-api-key`) tells the
/// user nothing about which knob to turn; this does.
public enum UserFacingError {
    public static func message(for error: Error) -> String {
        if let urlError = error as? URLError {
            return message(for: urlError)
        }
        let nsError = error as NSError
        if nsError.domain == NSURLErrorDomain {
            return message(for: URLError(URLError.Code(rawValue: nsError.code)))
        }
        if nsError.domain == NSPOSIXErrorDomain || nsError.domain == NSCocoaErrorDomain {
            if nsError.code == NSFileReadNoPermissionError || nsError.code == NSFileWriteNoPermissionError {
                return L("이 파일에 접근하지 못했어요. 파일을 다시 고르거나 설정에서 접근을 허용해주세요.",
                         "Couldn't access this file. Choose it again or allow access in Settings.")
            }
        }
        return message(forDescription: error.localizedDescription)
    }

    /// Provider error text (Anthropic/OpenAI/Composio bodies, HTTP codes) →
    /// what it means and what fixes it.
    public static func message(forDescription raw: String) -> String {
        let text = raw.lowercased()

        // Anthropic
        if text.contains("credit balance is too low") {
            return L("Anthropic 크레딧을 다 썼어요. console.anthropic.com › Plans & Billing에서 충전하거나 설정 › AI 키에 다른 키를 넣어주세요.",
                     "Your Anthropic credit is used up. Top up at console.anthropic.com › Plans & Billing or add another key in Settings › AI keys.")
        }
        if text.contains("invalid x-api-key") || text.contains("authentication_error") {
            return L("Anthropic 키를 쓸 수 없어요. 설정 › AI 키에 키를 다시 붙여 넣어주세요.",
                     "The Anthropic key doesn't work. Paste it again in Settings › AI keys.")
        }
        if text.contains("permission_error") {
            return L("이 키로는 이 모델을 쓸 수 없어요. 설정에서 모델이나 키를 바꿔주세요.",
                     "This key can't use that model. Change the model or key in Settings.")
        }
        if text.contains("rate_limit") || text.contains("http 429") || text.contains("(http 429)") {
            return L("요청이 너무 많았어요. 잠시 뒤에 다시 해주세요.",
                     "Too many requests. Try again in a moment.")
        }
        if text.contains("overloaded") || text.contains("http 529") || text.contains("http 503") {
            return L("서버가 지금 바빠요. 몇 분 뒤에 다시 해주세요.",
                     "The server is busy right now. Try again in a few minutes.")
        }
        if text.contains("not_found_error") && text.contains("model") {
            return L("고른 모델을 찾지 못했어요. 설정 › 모델에서 다른 모델을 골라주세요.",
                     "Couldn't find the selected model. Pick another in Settings › Model.")
        }

        // OpenAI
        if text.contains("insufficient_quota") || text.contains("exceeded your current quota") {
            return L("OpenAI 크레딧을 다 썼어요. platform.openai.com › Billing에서 충전하거나 설정 › AI 키에 다른 키를 넣어주세요.",
                     "Your OpenAI credit is used up. Top up at platform.openai.com › Billing or add another key in Settings › AI keys.")
                .replacingOccurrences(of: "떨어졋", with: "떨어졌")
        }
        if text.contains("incorrect api key") || text.contains("invalid_api_key") {
            return L("OpenAI 키를 쓸 수 없어요. 설정 › AI 키에 키를 다시 붙여 넣어주세요.",
                     "The OpenAI key doesn't work. Paste it again in Settings › AI keys.")
        }

        // Composio / connectors
        if text.contains("composio") && (text.contains("401") || text.contains("unauthorized") || text.contains("invalid api key")) {
            return L("Composio 키가 맞지 않아요. 설정 › 커넥터에서 키를 확인해주세요.",
                     "The Composio key didn't work. Check it in Settings › Connectors.")
        }
        if text.contains("no active connection") || text.contains("connected account") && text.contains("not found") {
            return L("아직 연결하지 않은 앱이에요. 설정 › 커넥터에서 연결해주세요.",
                     "That app isn't connected yet. Connect it in Settings › Connectors.")
        }

        // Missing keys, as ARCA phrases them itself
        if text.contains("key is required") || text.contains("add an anthropic key") || text.contains("add one in settings") {
            return L("설정 › AI 키에 Anthropic이나 OpenAI 키를 넣으면 쓸 수 있어요.",
                     "Add an Anthropic or OpenAI key in Settings › AI keys to use this.")
        }

        // Unknown: keep it short and strip the JSON noise.
        return String(compact(raw).prefix(220))
    }

    /// Drops the `{"type":"error",…}` wrapper when a provider body leaks through.
    private static func compact(_ raw: String) -> String {
        guard let start = raw.range(of: "\"message\":\"") else { return raw }
        let rest = raw[start.upperBound...]
        if let end = rest.range(of: "\"") {
            let inner = String(rest[..<end.lowerBound])
            if let prefixEnd = raw.range(of: "{") { return String(raw[..<prefixEnd.lowerBound]) + inner }
            return inner
        }
        return raw
    }

    private static func message(for error: URLError) -> String {
        switch error.code {
        case .notConnectedToInternet, .networkConnectionLost, .cannotConnectToHost, .cannotFindHost, .dnsLookupFailed:
            return L("인터넷에 연결하지 못했어요. 연결을 확인하고 다시 해주세요.",
                     "Couldn't connect to the internet. Check your connection and try again.")
        case .timedOut:
            return L("응답이 너무 늦어서 멈췄어요. 연결을 확인하고 다시 해주세요.",
                     "The request took too long. Check your connection and try again.")
        case .secureConnectionFailed, .serverCertificateUntrusted, .serverCertificateHasBadDate, .serverCertificateNotYetValid:
            return L("안전하게 연결하지 못했어요. VPN이나 프록시 설정을 확인해주세요.",
                     "Couldn't connect securely. Check your VPN or proxy settings.")
        default:
            return error.localizedDescription
        }
    }
}
