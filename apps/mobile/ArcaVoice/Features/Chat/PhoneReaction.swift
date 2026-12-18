import Foundation
import ArcaVoiceKit

/// Arca's reaction under a message the person sent, the same one the desktop chat shows
/// (`apps/desktop/apps/desktop/src/data/reaction.ts`): deterministic from the text, so the phone and the
/// Mac always agree and nothing travels through the relay. Read-only.
enum PhoneReaction: String, CaseIterable, Equatable {
    case heart, wave, wrench, bolt, laugh, fire, think, eyes

    // Same rules, same order as the desktop. JS `\b` is ASCII-only, so it is spelled out here:
    // ICU's `\b` would not break between "bug" and "가".
    private static let left = "(?<![A-Za-z0-9_])"
    private static let right = "(?![A-Za-z0-9_])"
    private static let rules: [(String, PhoneReaction)] = [
        ("\(left)(thanks?|thank you|thx|ty)\(right)|고마|감사|땡큐", .heart),
        ("^\\s*(yo|hi|hey|hello|sup|hiya|gm|morning)\(right)|안녕|하이|ㅎㅇ|좋은 ?아침", .wave),
        ("\(left)(bug|error|crash|broken|fail(ed|s|ing)?|fix)\(right)|버그|에러|오류|안 ?돼|고쳐|깨졌", .wrench),
        ("\(left)(ship|deploy|launch|release|build|run|make|create|write|implement|do it)\(right)|만들어|해줘|해 ?줘|배포|실행|빌드|작성|돌려", .bolt),
        ("\(left)(lol|lmao|haha)\(right)|ㅋㅋ|ㅎㅎ|😂|🤣", .laugh),
        ("\(left)(great|awesome|nice|love|amazing|perfect)\(right)|최고|좋아|멋지|대박|완벽", .fire),
        ("[?？]\\s*\\z|^(what|why|how|when|where|who|which|can|could|should|is|are|do|does)\(right)|뭐|왜|어떻게|언제|어디|누구|할까|인가", .think),
    ]

    static func of(_ text: String) -> PhoneReaction {
        rules.first { text.range(of: $0.0, options: [.regularExpression, .caseInsensitive]) != nil }?.1 ?? .eyes
    }

    /// SF Symbols, drawn by the system: never an emoji font.
    var symbol: String {
        switch self {
        case .heart: "heart.fill"
        case .wave: "hand.wave.fill"
        case .wrench: "wrench.fill"
        case .bolt: "bolt.fill"
        case .laugh: "face.smiling.fill"
        case .fire: "flame.fill"
        case .think: "ellipsis.bubble.fill"
        case .eyes: "eyes"
        }
    }

    var name: String {
        switch self {
        case .heart: L("하트", "a heart")
        case .wave: L("손 흔들기", "a wave")
        case .wrench: L("렌치", "a wrench")
        case .bolt: L("번개", "a bolt")
        case .laugh: L("웃음", "a laugh")
        case .fire: L("불꽃", "fire")
        case .think: L("생각 중", "thinking")
        case .eyes: L("지켜보는 눈", "eyes on it")
        }
    }

    /// Spoken by VoiceOver, since the chip itself is only a glyph.
    var label: String { L("Arca의 반응: \(name)", "Arca’s reaction: \(name)") }
}
