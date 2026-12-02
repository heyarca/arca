import Foundation

enum WatchLanguage {
    static var isKorean: Bool {
        Locale.preferredLanguages.first?.hasPrefix("ko") == true
    }
}

func L(_ ko: String, _ en: String) -> String {
    WatchLanguage.isKorean ? ko : en
}
