#if os(iOS)
import ArcaVoiceKit
import SwiftUI

/// The chat drawer, laid out like the Mac sidebar: the main chat on top, World under it, the Mac's
/// thread cards in the Mac order, this iPhone's own chats, and the profile row with Settings at the
/// bottom.
struct PhoneMacDrawer: View {
    let link: PhoneMacLink
    let ownerName: String
    let phoneSelected: String?
    let onOpenMac: (RelayThread) -> Void
    let onNewMac: () -> Void
    let onOpenPhone: (String) -> Void
    let onNewPhone: () -> Void
    let onWorld: () -> Void
    let onSettings: () -> Void
    var store = ChatProjectsStore.shared
    @State private var phoneOpen = false

    private var cards: [RelayThread] { link.threads.filter { $0.main != true && (($0.tier ?? 3) <= 3) } }
    private var shelved: [RelayThread] { link.threads.filter { ($0.tier ?? 3) > 3 } }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            header
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 4) {
                    linkBanner
                    mainRow
                    navRow(title: L("월드", "World"), asset: "TabWorld", id: "drawer-world", action: onWorld)
                    if link.isLinked {
                        sectionLabel(link.runningCount > 0 ? L("쓰레드 · \(link.runningCount)개 실행 중", "Threads · \(link.runningCount) running")
                                                           : L("쓰레드", "Threads"))
                        ForEach(cards) { thread in card(thread) }
                        if cards.isEmpty, link.state == .online {
                            Text(L("맥에 다른 대화가 없어요", "No other chats on your Mac"))
                                .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                                .padding(.horizontal, 20).padding(.vertical, 6)
                        }
                        if !shelved.isEmpty {
                            sectionLabel(L("정리됨", "Settled"))
                            ForEach(shelved.prefix(5)) { thread in card(thread) }
                        }
                    }
                    phoneSection
                }
                .padding(.bottom, 16)
            }
            .scrollIndicators(.hidden)
            profileRow
        }
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
    }

    // MARK: - Header

    private var header: some View {
        HStack(spacing: 10) {
            Text("Arca").arcaTypography(size: 28, lineHeight: 34, weight: .bold, tracking: -0.5)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            Button(action: link.isLinked ? onNewMac : onNewPhone) {
                Image(systemName: "square.and.pencil").font(.system(size: 17, weight: .medium))
                    .frame(width: 44, height: 44).arcaGlass(radius: 22)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(L("새 대화", "New chat"))
            .accessibilityIdentifier("drawer-new")
        }
        .padding(.leading, 20).padding(.trailing, 14).padding(.top, 8).padding(.bottom, 10)
    }

    @ViewBuilder private var linkBanner: some View {
        switch link.state {
        case .offline:
            HStack(spacing: 10) {
                Image(systemName: "desktopcomputer.trianglebadge.exclamationmark")
                    .font(.system(size: 15, weight: .medium)).foregroundStyle(ArcaTheme.mute)
                VStack(alignment: .leading, spacing: 1) {
                    Text(L("맥 연결 안 됨", "Mac not connected")).arcaTypography(size: 14, lineHeight: 19, weight: .semibold)
                    Text(lastSeenLine).arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
                }
                Spacer(minLength: 0)
            }
            .padding(12)
            .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
            .padding(.horizontal, 12).padding(.bottom, 6)
            .accessibilityElement(children: .combine)
        case .connecting:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text(L("맥에 연결하는 중", "Connecting to your Mac")).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
            }
            .padding(.horizontal, 20).padding(.bottom, 6)
        case .online, .noMac:
            EmptyView()
        }
    }

    private var lastSeenLine: String {
        guard let seen = link.lastSeen else { return L("맥이 켜지면 이어서 할게요", "Arca picks up when your Mac is back") }
        return L("\(PhoneCard.ago(from: seen)) 전에 연결됨 · 맥이 켜지면 이어서 할게요", "Last seen \(PhoneCard.ago(from: seen)) ago")
    }

    // MARK: - Main chat and nav

    private var mainRow: some View {
        let main = link.mainThread
        let selected = link.isLinked ? link.openThread?.id == main?.id && main != nil : phoneSelected == PhoneChatStorage.mainID
        return Button {
            if link.isLinked, let main { onOpenMac(main) } else { onOpenPhone(PhoneChatStorage.mainID) }
        } label: {
            HStack(spacing: 12) {
                Image("ArcaCurrentCharacter").resizable().scaledToFit()
                    .frame(width: 30, height: 30)
                    .frame(width: 40, height: 40)
                    .background(ArcaTheme.o1.opacity(0.12), in: Circle())
                VStack(alignment: .leading, spacing: 1) {
                    Text(L("메인 채팅", "Main chat")).arcaTypography(size: 17, lineHeight: 22, weight: .semibold)
                    Text(link.isLinked ? (link.state == .online ? L("맥의 Arca", "Arca on your Mac") : L("맥 연결 안 됨", "Mac not connected"))
                                       : L("이 iPhone", "This iPhone"))
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute).lineLimit(1)
                }
                Spacer(minLength: 0)
                if link.waitingCount > 0 {
                    Text("\(link.waitingCount)")
                        .arcaTypography(size: 12, lineHeight: 16, weight: .bold)
                        .foregroundStyle(.white)
                        .padding(.horizontal, 7).frame(minWidth: 22, minHeight: 22)
                        .background(Color(hex: 0xE8A317), in: Capsule())
                        .accessibilityLabel(L("승인 대기 \(link.waitingCount)개", "\(link.waitingCount) waiting on you"))
                }
            }
            .padding(.horizontal, 12).padding(.vertical, 9)
            .background(selected ? ArcaTheme.surface : .clear, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.arcaPress)
        .padding(.horizontal, 8)
        .accessibilityIdentifier("drawer-main")
    }

    private func navRow(title: String, asset: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 12) {
                Image(asset).resizable().renderingMode(.template).scaledToFit()
                    .frame(width: 20, height: 20).frame(width: 40)
                Text(title).arcaTypography(size: 16, lineHeight: 21, weight: .medium)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12).frame(minHeight: 44)
            .contentShape(Rectangle())
        }
        .buttonStyle(.arcaPress)
        .padding(.horizontal, 8)
        .accessibilityIdentifier(id)
    }

    private func sectionLabel(_ text: String) -> some View {
        Text(text).arcaTypography(size: 13, lineHeight: 18, weight: .medium)
            .foregroundStyle(ArcaTheme.mute)
            .accessibilityAddTraits(.isHeader)
            .padding(.horizontal, 20).padding(.top, 16).padding(.bottom, 2)
    }

    // MARK: - Thread card (desktop ThreadList CardBody)

    private func card(_ thread: RelayThread) -> some View {
        PhoneThreadCard(thread: thread, selected: link.openThread?.id == thread.id, dimmed: link.state != .online) {
            onOpenMac(thread)
        }
        .padding(.horizontal, 8)
    }

    // MARK: - This iPhone

    @ViewBuilder private var phoneSection: some View {
        let chats = store.index.allConversations.filter { PhoneChatStorage.isLocal($0.id) && $0.id != PhoneChatStorage.mainID }
        if link.isLinked {
            Button {
                withAnimation(.spring(response: 0.3, dampingFraction: 0.86)) { phoneOpen.toggle() }
            } label: {
                HStack(spacing: 6) {
                    Text(L("이 iPhone", "This iPhone")).arcaTypography(size: 13, lineHeight: 18, weight: .medium)
                    Image(systemName: "chevron.right").font(.system(size: 10, weight: .semibold))
                        .rotationEffect(.degrees(phoneOpen ? 90 : 0))
                    Spacer(minLength: 0)
                }
                .foregroundStyle(ArcaTheme.mute)
                .padding(.horizontal, 20).padding(.top, 16).padding(.bottom, 2)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(phoneOpen ? L("펼침", "Expanded") : L("접힘", "Collapsed"))
            if phoneOpen {
                phoneRow(id: PhoneChatStorage.mainID, title: L("iPhone 대화", "iPhone chat"), symbol: "iphone")
                ForEach(chats.prefix(12)) { phoneRow(id: $0.id, title: $0.title, symbol: "bubble.left") }
            }
        } else {
            sectionLabel(L("대화", "Chats"))
            ForEach(chats.prefix(30)) { phoneRow(id: $0.id, title: $0.title, symbol: "bubble.left") }
            if chats.isEmpty {
                Text(L("맥에서 Arca에 로그인하면 맥의 대화가 여기 보여요", "Sign in to Arca on your Mac to see its chats here"))
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                    .padding(.horizontal, 20).padding(.vertical, 6)
            }
        }
    }

    private func phoneRow(id: String, title: String, symbol: String) -> some View {
        let selected = link.openThread == nil && phoneSelected == id
        return Button { onOpenPhone(id) } label: {
            HStack(spacing: 10) {
                Image(systemName: symbol).font(.system(size: 13, weight: .medium)).foregroundStyle(ArcaTheme.dim).frame(width: 18)
                Text(title).arcaTypography(size: 15, lineHeight: 20, weight: selected ? .semibold : .regular).lineLimit(1)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12).frame(minHeight: 40)
            .background(selected ? ArcaTheme.surface : .clear, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 8)
    }

    // MARK: - Profile row (Mac bottom-left account row)

    private var profileRow: some View {
        Button(action: onSettings) {
            HStack(spacing: 10) {
                ProfileIdentityAvatar(name: ownerName.isEmpty ? "Arca" : ownerName, size: 34)
                VStack(alignment: .leading, spacing: 0) {
                    Text(ownerName.isEmpty ? L("나", "Me") : ownerName)
                        .arcaTypography(size: 15, lineHeight: 20, weight: .semibold).lineLimit(1)
                    Text(macLine).arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.mute).lineLimit(1)
                }
                Spacer(minLength: 0)
                Image(systemName: "gearshape").font(.system(size: 17, weight: .medium))
                    .foregroundStyle(ArcaTheme.dim)
                    .frame(width: 36, height: 36)
            }
            .padding(.horizontal, 12).padding(.vertical, 10)
            .contentShape(Rectangle())
        }
        .buttonStyle(.arcaPress)
        .padding(.horizontal, 8).padding(.bottom, 6)
        .overlay(alignment: .top) { Rectangle().fill(ArcaTheme.line).frame(height: 1) }
        .accessibilityLabel(L("설정", "Settings"))
        .accessibilityIdentifier("drawer-settings")
    }

    private var macLine: String {
        switch link.state {
        case .online: L("맥 연결됨", "Mac connected")
        case .connecting: L("맥에 연결하는 중", "Connecting to Mac")
        case .offline: L("맥 연결 안 됨", "Mac not connected")
        case .noMac: L("이 iPhone만 사용 중", "Using this iPhone only")
        }
    }
}

/// One Mac thread card: project monogram and name, status pill or age; bold title; branch, diff and
/// the provider's mark. Working cards breathe like the Mac's; waiting cards get the amber edge.
struct PhoneThreadCard: View {
    let thread: RelayThread
    var selected = false
    var dimmed = false
    let action: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var scheme

    private var pill: PhoneCard.Pill? { dimmed ? nil : PhoneCard.pill(thread.status) }
    private var running: Bool { pill == .working || pill == .starting }
    private var waiting: Bool { pill == .waiting }

    var body: some View {
        Button(action: action) {
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 6) {
                    projectBadge
                    if thread.pinned == true {
                        Image(systemName: "pin.fill").font(.system(size: 9, weight: .semibold)).foregroundStyle(ArcaTheme.mute)
                    }
                    Text(thread.projectTitle?.isEmpty == false ? thread.projectTitle! : L("프로젝트 없음", "No project"))
                        .arcaTypography(size: 12, lineHeight: 16, weight: .medium).foregroundStyle(ArcaTheme.mute).lineLimit(1)
                    Spacer(minLength: 4)
                    trailing
                }
                Text(thread.title)
                    .arcaTypography(size: 15, lineHeight: 20, weight: waiting || pill == .done || pill == .failed ? .bold : .semibold, tracking: -0.15)
                    .lineLimit(1)
                HStack(spacing: 6) {
                    if let branch = thread.branch {
                        Image(systemName: "arrow.triangle.branch").font(.system(size: 10, weight: .medium))
                        Text(branch).font(.system(size: 11, design: .monospaced)).lineLimit(1).truncationMode(.middle)
                    }
                    Spacer(minLength: 4)
                    if let diff = thread.diff {
                        HStack(spacing: 4) {
                            if diff.additions > 0 { Text("+\(Self.compact(diff.additions))").foregroundStyle(ArcaTheme.live) }
                            if diff.deletions > 0 { Text("\u{2212}\(Self.compact(diff.deletions))").foregroundStyle(ArcaTheme.rec) }
                        }
                        .arcaTypography(size: 11.5, lineHeight: 16, weight: .semibold).monospacedDigit()
                    }
                    if let mark = PhoneCard.mark(thread.provider, model: thread.model) {
                        Image("Brand-\(mark)").resizable().renderingMode(.template).scaledToFit()
                            .frame(width: 11, height: 11).foregroundStyle(ArcaTheme.dim)
                            .frame(width: 18, height: 18)
                            .background(ArcaTheme.surface3, in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                            .accessibilityHidden(true)
                    }
                }
                .foregroundStyle(ArcaTheme.mute)
                .frame(minHeight: thread.branch == nil && thread.diff == nil && PhoneCard.mark(thread.provider, model: thread.model) == nil ? 0 : 18)
            }
            .padding(.leading, 13).padding(.trailing, 12).padding(.vertical, 10)
            .background { background }
            .overlay(alignment: .leading) { edge }
            .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
            .opacity(dimmed ? 0.62 : 1)
            .contentShape(Rectangle())
        }
        .buttonStyle(.arcaPress)
        .accessibilityElement(children: .combine)
        .accessibilityValue(pill.map(PhoneCard.title) ?? "")
        .accessibilityAddTraits(selected ? .isSelected : [])
    }

    @ViewBuilder private var trailing: some View {
        if let pill {
            HStack(spacing: 5) {
                if pill == .done {
                    Image(systemName: "checkmark").font(.system(size: 10, weight: .bold))
                } else {
                    Circle().frame(width: 6, height: 6)
                        .phaseAnimator(running && !reduceMotion ? [0.35, 1] : [1]) { dot, phase in dot.opacity(phase) }
                        animation: { _ in .easeInOut(duration: 0.8) }
                }
                Text(PhoneCard.title(pill) + waitedSuffix)
            }
            .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
            .monospacedDigit()
            .foregroundStyle(pillColor(pill))
        } else if let at = PhoneCard.date(thread.updatedAt) {
            Text(PhoneCard.ago(from: at)).arcaTypography(size: 12, lineHeight: 16).monospacedDigit().foregroundStyle(ArcaTheme.mute)
        }
    }

    private var waitedSuffix: String {
        guard waiting, let at = PhoneCard.date(thread.waitingSince), Date.now.timeIntervalSince(at) >= 60 else { return "" }
        return " " + PhoneCard.ago(from: at)
    }

    private func pillColor(_ pill: PhoneCard.Pill) -> Color {
        switch pill {
        case .working, .starting, .done: ArcaTheme.live
        case .waiting: scheme == .dark ? Color(hex: 0xF0B84A) : Color(hex: 0xA86F00)
        case .failed: ArcaTheme.rec
        case .plan: scheme == .dark ? Color(hex: 0xB8A3F0) : Color(hex: 0x6B4FBF)
        }
    }

    @ViewBuilder private var background: some View {
        if selected {
            ArcaTheme.surface
        } else if running {
            LinearGradient(colors: [ArcaTheme.ember.opacity(0.08), .clear], startPoint: .leading, endPoint: UnitPoint(x: 0.62, y: 0.5))
        } else {
            Color.clear
        }
    }

    @ViewBuilder private var edge: some View {
        if running || waiting {
            Capsule().fill(waiting ? Color(hex: 0xE8A317) : ArcaTheme.ember)
                .frame(width: 3).padding(.vertical, 9)
                .phaseAnimator(running && !reduceMotion ? [0.55, 1] : [1]) { bar, phase in bar.opacity(phase) }
                animation: { _ in .easeInOut(duration: 1.2) }
        }
    }

    @ViewBuilder private var projectBadge: some View {
        let title = thread.projectTitle ?? ""
        if let id = thread.projectId, !title.isEmpty {
            Text(PhoneCard.monogram(title))
                .font(.system(size: 8.5, weight: .bold)).foregroundStyle(.white)
                .frame(width: 16, height: 16)
                .background(Color(hex: PhoneCard.color(id)), in: RoundedRectangle(cornerRadius: 4.5, style: .continuous))
                .accessibilityHidden(true)
        } else {
            Image(systemName: "bubble.left").font(.system(size: 10, weight: .medium)).foregroundStyle(ArcaTheme.mute)
                .frame(width: 16, height: 16)
        }
    }

    static func compact(_ n: Int) -> String {
        n >= 10_000 ? "\(Int((Double(n) / 1000).rounded()))k" : n >= 1000 ? String(format: "%.1fk", Double(n) / 1000) : "\(n)"
    }
}
#endif
