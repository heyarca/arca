import Foundation

struct RingProfile {
    static let min = RingProfile()
    let handle = "min"
    let name = "Minsung Park"
    let role = "Founder, Arca Labs"
    let phone = "+821099427360"
    let instagram = "minthezone"
    let linkedIn = URL(string: "https://www.linkedin.com/in/minsungparkzone")!
    let x = URL(string: "https://x.com/methezone")!
    let site = URL(string: "https://link.heyarca.app")!

    var vcard: URL { site.appending(path: "cards/\(handle).vcf") }

    struct Invocation: Equatable, Identifiable {
        let id = UUID()
        let code: String?
    }

    func invocation(_ url: URL) -> Invocation? {
        guard let parts = URLComponents(url: url, resolvingAgainstBaseURL: false),
              parts.scheme?.lowercased() == "https", parts.host?.lowercased() == site.host,
              parts.path == "/c/\(handle)" || parts.path == "/c/\(handle)/" else { return nil }
        let raw = parts.queryItems?.first { $0.name == "t" }?.value
        let code = raw.flatMap { $0.wholeMatch(of: /[A-Za-z0-9]{1,16}/) == nil ? nil : $0 }
        return Invocation(code: code)
    }

    func greeting(code: String?, korean: Bool) -> String {
        let prefix = code.map { "(#\($0)) " } ?? ""
        return prefix + (korean ? "안녕하세요 민성님, 오늘 만나서 반가웠어요!" : "Hi Minsung, great meeting you today!")
    }

    func channels(message: String, korean: Bool) -> [(icon: String, label: String, url: URL)] {
        let body = message.addingPercentEncoding(withAllowedCharacters: .alphanumerics) ?? ""
        return [
            ("imessage", korean ? "문자 / iMessage" : "Messages", URL(string: "sms:\(phone)&body=\(body)")!),
            ("instagram", "Instagram", URL(string: "https://ig.me/m/\(instagram)?text=\(body)")!),
            ("whatsapp", "WhatsApp", URL(string: "https://wa.me/\(phone.dropFirst())?text=\(body)")!),
            ("linkedin", "LinkedIn", linkedIn),
            ("x", "X", x),
        ]
    }
}
