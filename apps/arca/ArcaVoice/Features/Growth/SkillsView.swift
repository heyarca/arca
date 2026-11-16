import SwiftUI
import SwiftData
import ArcaVoiceKit

/// Everything ARCA can do, as a skill tree: what each skill does, whether
/// it's awake (its key or connector is in place), how often it's been used,
/// and a way to try it right now. Usage leveles the skill up — an honest
/// mirror of how the companion has actually been working for you.
struct SkillsView: View {
    struct Skill: Identifiable {
        let id: String
        let name: String
        let blurb: String
        let symbol: String
        let tint: Color
        let event: CompanionProgress.Event?
        let requirement: Requirement
        let tryPrompt: String?

        enum Requirement { case none, anthropic, openAI, connector(String), screenRecording }
    }

    @State private var progress = CompanionProgress.shared
    @State private var hub = ConnectorHub()
    var onTry: ((String) -> Void)? = nil

    static var catalog: [Skill] {
        [
            Skill(id: "brain", name: L("브레인", "Brain"),
                  blurb: L("회의와 대화에서 알게 된 것을 하나로 이어요. 숨은 연결도 찾아요.", "Links what it learns from meetings and chats. Finds hidden connections too."),
                  symbol: "brain.head.profile", tint: Color(hex: 0x9B7BFF), event: .insightWoven, requirement: .anthropic,
                  tryPrompt: L("내 기억에서 최근 프로젝트 관련 내용을 찾아서 정리해줘", "Search my memory for recent project notes and organize them")),
            Skill(id: "ears", name: L("회의 요약", "Meeting notes"),
                  blurb: L("녹음을 받아쓰고 요약, 결정, 할 일로 정리해요.", "Transcribes recordings into a summary, decisions and to-dos."),
                  symbol: "waveform", tint: Color(hex: 0xFF7A1A), event: .meetingSummarized, requirement: .anthropic, tryPrompt: nil),
            Skill(id: "diarize", name: L("화자 분리", "Speaker separation"),
                  blurb: L("여러 명이 말해도 누가 말했는지 구분해요.", "Tells who said what, even with many people."),
                  symbol: "person.2.wave.2", tint: Color(hex: 0xFF6FA8), event: nil, requirement: .openAI, tryPrompt: nil),
            Skill(id: "eyes", name: L("하루 리포트", "Day report"),
                  blurb: L("5분마다 화면을 보고, 저녁에 하루를 정리해서 알려줘요.", "Checks your screen every 5 minutes and sums up your day each evening."),
                  symbol: "eye.fill", tint: Color(hex: 0x4C8DFF), event: .dayReport, requirement: .screenRecording, tryPrompt: nil),
            Skill(id: "todo", name: L("할 일 맡기기", "Hand off to-dos"),
                  blurb: L("대화에서 할 일을 만들어요. 반복되는 일은 대신 처리해요.", "Makes to-dos from chat. Handles the routine ones for you."),
                  symbol: "checklist", tint: Color(hex: 0x3DC26F), event: .todoDone, requirement: .none,
                  tryPrompt: L("내일 오전까지 IR 덱 초안 다시 보기 할 일 만들어줘", "Create a to-do to review the IR deck draft by tomorrow morning")),
            Skill(id: "web", name: L("웹 검색", "Web search"),
                  blurb: L("최신 정보는 웹에서 찾고 출처를 함께 보여줘요.", "Looks up current info on the web and shows sources."),
                  symbol: "magnifyingglass", tint: Color(hex: 0xFFC531), event: nil, requirement: .anthropic,
                  tryPrompt: L("오늘 환율(USD/KRW) 확인해서 알려줘", "Check today's USD/KRW rate")),
            Skill(id: "notes", name: L("문서 작성", "Write documents"),
                  blurb: L("리포트와 초안을 노트로 만들어 저장해요.", "Saves reports and drafts as notes."),
                  symbol: "doc.badge.plus", tint: Color(hex: 0x2ED3DE), event: .noteSaved, requirement: .anthropic,
                  tryPrompt: L("최근 회의 3개를 바탕으로 주간 리포트를 써서 노트로 저장해줘", "Write a weekly report from my last three meetings and save it as a note")),
            Skill(id: "browser", name: L("브라우저 작업", "Browser tasks"),
                  blurb: L("브라우저에서 여러 단계 작업을 대신 해요.", "Does multi-step tasks in your browser for you."),
                  symbol: "globe", tint: Color(hex: 0x477EE9), event: .browserTask, requirement: .none, tryPrompt: nil),
            Skill(id: "gmail", name: L("메일 보내기", "Send email"),
                  blurb: L("회의록을 메일로 보내요. 답장 초안도 써요.", "Emails meeting notes. Drafts replies too."),
                  symbol: "envelope", tint: Color(hex: 0xEA4335), event: nil, requirement: .connector("GMAIL"), tryPrompt: nil),
            Skill(id: "calendar", name: L("일정 등록", "Calendar"),
                  blurb: L("대화에서 바로 일정을 만들어요. 다시 묻지 않아요.", "Adds events straight from chat. No extra questions."),
                  symbol: "calendar", tint: Color(hex: 0x34A853), event: nil, requirement: .connector("GOOGLECALENDAR"),
                  tryPrompt: L("내일 오후 3시 팀 싱크 1시간 잡아줘", "Book a one-hour team sync tomorrow at 3 PM")),
        ]
    }

    #if os(macOS)
    private let columns = [GridItem(.adaptive(minimum: 260), spacing: 12, alignment: .top)]
    #else
    private let columns = [GridItem(.adaptive(minimum: 260), spacing: 12)]
    #endif

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                header
                LazyVGrid(columns: columns, spacing: 12) {
                    ForEach(Self.catalog) { skill in
                        SkillCard(skill: skill, awake: Self.isAwake(skill, accounts: hub.accounts), uses: skill.event.map(progress.count) ?? 0) {
                            if let prompt = skill.tryPrompt { onTry?(prompt) }
                        }
                    }
                }
            }
            .padding(24)
        }
        #if os(macOS)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg.ignoresSafeArea())
        #else
        .background(ArcaTheme.bg.ignoresSafeArea())
        #endif
        .task { await hub.refresh() }
    }

    private var header: some View {
        HStack(alignment: .center, spacing: 16) {
            ArcaAvatarView(size: 56)
            VStack(alignment: .leading, spacing: 4) {
                Text(L("스킬", "Skills"))
                    #if os(macOS)
                    .arcaTypography(size: 22, lineHeight: 28, weight: .semibold)
                    .tracking(-0.352)
                    #else
                    .font(.system(.title2, design: .rounded, weight: .bold))
                    #endif
                Text(L("Lv.\(progress.level) · 쓸수록 자라요. 잠긴 스킬은 키를 넣거나 앱을 연결하면 열려요.",
                       "Lv.\(progress.level) · Grows as you use it. Add a key or connect an app to unlock skills."))
                    #if os(macOS)
                    .arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                    #else
                    .font(.callout).foregroundStyle(.white.opacity(0.6))
                    #endif
                LevelStrip(progress: progress)
            }
            Spacer()
        }
    }

    static func isAwake(_ skill: Skill, accounts: [String: String]) -> Bool {
        switch skill.requirement {
        case .none: return true
        case .anthropic: return ArcaCloud.anthropicKey != nil
        case .openAI: return KeychainStore.get(.openAI) != nil
        case .connector(let slug): return accounts[slug] != nil
        case .screenRecording:
            #if os(macOS)
            return MacPermission.screenRecording.isGranted && (UserDefaults.standard.object(forKey: "dayTrackerEnabled") as? Bool ?? false)
            #else
            return false
            #endif
        }
    }
}

private struct SkillCard: View {
    let skill: SkillsView.Skill
    let awake: Bool
    let uses: Int
    let onTry: () -> Void

    private var skillLevel: Int { uses == 0 ? 0 : min(5, 1 + Int(log2(Double(uses) + 1))) }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                ZStack {
                    Circle().fill(skill.tint.opacity(awake ? 0.25 : 0.08)).frame(width: 40, height: 40)
                    Image(systemName: awake ? skill.symbol : "lock.fill")
                        .font(.system(size: 16, weight: .bold))
                        #if os(macOS)
                        .foregroundStyle(awake ? ArcaTheme.ink : ArcaTheme.mute)
                        #else
                        .foregroundStyle(awake ? skill.tint : .white.opacity(0.4))
                        #endif
                }
                VStack(alignment: .leading, spacing: 2) {
                    #if os(macOS)
                    Text(skill.name).arcaTypography(size: 16, lineHeight: 20, weight: .semibold)
                    #else
                    Text(skill.name).font(.system(.headline, design: .rounded))
                    #endif
                    HStack(spacing: 3) {
                        ForEach(0..<5, id: \.self) { i in
                            Image(systemName: i < skillLevel ? "star.fill" : "star")
                                .font(.system(size: 9))
                                #if os(macOS)
                                .foregroundStyle(i < skillLevel ? ArcaTheme.o1 : ArcaTheme.mute.opacity(0.4))
                                #else
                                .foregroundStyle(i < skillLevel ? skill.tint : .white.opacity(0.2))
                                #endif
                        }
                        if uses > 0 {
                            #if os(macOS)
                            Text(L("\(uses)회", "\(uses)×")).arcaTypography(size: 12, lineHeight: 16).monospacedDigit().foregroundStyle(ArcaTheme.mute)
                            #else
                            Text(L("\(uses)회", "\(uses)×")).font(.caption).foregroundStyle(.white.opacity(0.4))
                            #endif
                        }
                    }
                }
                Spacer()
            }
            #if os(macOS)
            Text(skill.blurb).arcaTypography(size: 15, lineHeight: 20).foregroundStyle(ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)
            #else
            Text(skill.blurb).font(.callout).foregroundStyle(.white.opacity(0.65))
                .fixedSize(horizontal: false, vertical: true)
            #endif
            HStack {
                Text(statusText)
                    #if os(macOS)
                    .arcaTypography(size: 12, lineHeight: 16, weight: .medium)
                    .foregroundStyle(awake ? ArcaTheme.dim : ArcaTheme.o1)
                    #else
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(awake ? .green : .orange)
                    #endif
                Spacer()
                if awake, skill.tryPrompt != nil {
                    Button(action: onTry) {
                        Label(L("써보기", "Try it"), systemImage: "play.fill")
                            #if os(macOS)
                            .arcaTypography(size: 15, lineHeight: 20, weight: .medium)
                            .padding(.horizontal, 14).frame(minHeight: 44)
                            .background(ArcaTheme.surface2, in: Capsule())
                            .foregroundStyle(ArcaTheme.ink)
                            #else
                            .font(.caption.weight(.bold))
                            .padding(.horizontal, 10).padding(.vertical, 6)
                            .background(skill.tint.opacity(0.22), in: Capsule())
                            .foregroundStyle(skill.tint)
                            #endif
                    }
                    .buttonStyle(.arcaPress)
                }
            }
        }
        #if os(macOS)
        .padding(18)
        .frame(maxHeight: .infinity, alignment: .topLeading)
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26, style: .continuous))
        #else
        .padding(14)
        .background(.white.opacity(awake ? 0.06 : 0.03), in: RoundedRectangle(cornerRadius: 16))
        .overlay(RoundedRectangle(cornerRadius: 16).strokeBorder(awake ? skill.tint.opacity(0.3) : .white.opacity(0.06)))
        #endif
    }

    private var statusText: String {
        if awake { return L("쓸 수 있어요", "Ready") }
        switch skill.requirement {
        case .anthropic: return L("설정에서 Anthropic 키를 넣어주세요", "Add an Anthropic key in Settings")
        case .openAI: return L("설정에서 OpenAI 키를 넣어주세요", "Add an OpenAI key in Settings")
        case .connector(let slug): return L("연결된 앱에서 \(slug.capitalized) 연결하기", "Connect \(slug.capitalized) in Connected apps")
        case .screenRecording: return L("화면 기록과 하루 기록을 켜주세요", "Turn on Screen Recording and Day log")
        case .none: return L("쓸 수 있어요", "Ready")
        }
    }
}

/// Level + XP bar + coins, shared by Skills and Shop headers. On one row the
/// bar caps at 160pt; when the pane is too narrow for that row, the strip
/// wraps into two rows instead of overlapping or clipping.
struct LevelStrip: View {
    let progress: CompanionProgress
    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                level
                xpBar.frame(width: 160)
                xp
                coins
            }
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 10) {
                    level
                    xpBar
                    xp
                }
                coins
            }
        }
    }

    private var level: some View {
        Text("Lv.\(progress.level)")
            #if os(macOS)
            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
            .foregroundStyle(ArcaTheme.o1)
            #else
            .font(.system(.caption, design: .rounded, weight: .heavy))
            .foregroundStyle(ArcaFace.ember)
            #endif
    }

    private var xp: some View {
        Text("\(progress.xpIntoLevel)/\(progress.xpPerLevel) XP")
            #if os(macOS)
            .arcaTypography(size: 12, lineHeight: 16).monospacedDigit().foregroundStyle(ArcaTheme.mute)
            #else
            .font(.caption.monospacedDigit()).foregroundStyle(.white.opacity(0.5))
            #endif
    }

    private var coins: some View {
        Label("\(progress.coins)", systemImage: "circle.hexagongrid.circle.fill")
            #if os(macOS)
            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
            .foregroundStyle(ArcaTheme.o1)
            #else
            .font(.system(.caption, design: .rounded, weight: .bold))
            .foregroundStyle(Color(hex: 0xFFC531))
            #endif
    }

    /// Greedy capsule: fills whatever width is offered (capped at 160pt on the
    /// single-row layout), so it shrinks with the pane instead of pushing the
    /// texts out.
    private var xpBar: some View {
        GeometryReader { geo in
            ZStack(alignment: .leading) {
                #if os(macOS)
                Capsule().fill(ArcaTheme.progressTrack)
                Capsule().fill(ArcaTheme.ember)
                    .frame(width: geo.size.width * CGFloat(progress.xpIntoLevel) / CGFloat(progress.xpPerLevel))
                #else
                Capsule().fill(.white.opacity(0.10))
                Capsule().fill(ArcaFace.ember)
                    .frame(width: geo.size.width * CGFloat(progress.xpIntoLevel) / CGFloat(progress.xpPerLevel))
                #endif
            }
        }
        .frame(height: 8)
    }
}
#if DEBUG && os(macOS)

extension SkillsView {
    static func cardsFixture() -> some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 260), spacing: 12, alignment: .top)], spacing: 12) {
            SkillCard(skill: catalog[0], awake: false, uses: 0, onTry: {})
            SkillCard(skill: catalog[4], awake: true, uses: 128, onTry: {})
            SkillCard(skill: Skill(id: "fictional-long", name: L("긴 이름의 연구 협력 문서 작성", "Long research collaboration document skill"),
                                  blurb: L("긴 설명과 버튼이 겹치지 않는지 확인하는 가상의 스킬이에요.", "A fictional skill with a long description to check wrapping beside its status and action."),
                                  symbol: "doc", tint: ArcaTheme.ember, event: nil, requirement: .connector("FICTIONAL CALENDAR"), tryPrompt: nil),
                      awake: false, uses: 2, onTry: {})
            SkillCard(skill: catalog[6], awake: true, uses: 0, onTry: {})
        }.allowsHitTesting(false)
    }
}
#endif
