#if os(macOS)
import SwiftUI
import ArcaVoiceKit

/// Login and logout for an app with no server. An "account" is a fully
/// separate space on this Mac — its own library, memory, keys and companion.
/// Logging out starts a brand-new space (and therefore the first-run hatch);
/// logging in is picking an existing space. Both relaunch, because the store
/// is chosen at launch.
@MainActor
enum AccountSwitcher {
    static func logOutToFreshAccount() {
        let account = AccountStore.add(displayName: L("새 친구", "New friend"), email: nil)
        AccountStore.switchTo(id: account.id)
        MacPermissionCoach.shared.relaunch()
    }

    static func logIn(to account: ArcaAccount) {
        AccountStore.switchTo(id: account.id)
        MacPermissionCoach.shared.relaunch()
    }

    static var current: ArcaAccount { AccountStore.current() }
    static var all: [ArcaAccount] { AccountStore.all() }

    /// A companion-named label for an account when it has hatched one.
    static func label(for account: ArcaAccount) -> String {
        account.displayName
    }
}

/// The sidebar's account chip: who is logged in, switch, log out.
struct AccountChip: View {
    @Environment(\.colorScheme) private var colorScheme
    var compact = false
    @State private var showingDevices = false
    @State private var accounts = AccountSwitcher.all
    @State private var current = AccountSwitcher.current
    @State private var confirmLogout = false

    var body: some View {
        Menu {
            Section(L("로그인된 계정", "Logged in as")) {
                Label(current.displayName, systemImage: "person.crop.circle.fill")
            }
            if accounts.count > 1 {
                Section(L("다른 계정으로 로그인", "Switch account")) {
                    ForEach(accounts.filter { $0.id != current.id }) { account in
                        Button {
                            AccountSwitcher.logIn(to: account)
                        } label: {
                            Label(account.displayName, systemImage: "person")
                        }
                    }
                }
            }
            Divider()
            if compact {
                Button(L("기기 및 동기화 상태", "Devices and sync status")) { showingDevices = true }
            }
            Button(role: .destructive) {
                confirmLogout = true
            } label: {
                Label(L("로그아웃하고 새로 시작하기", "Log out and start fresh"), systemImage: "rectangle.portrait.and.arrow.right")
            }
        } label: {
            HStack(spacing: 10) {
                Text(String(current.displayName.prefix(1)))
                    .arcaTypography(size: compact ? 13 : 12, lineHeight: compact ? 17 : 16, weight: .semibold)
                    .foregroundStyle(.white)
                    .frame(width: compact ? 32 : 28, height: compact ? 32 : 28)
                    .background(LinearGradient(colors: [Color(hex: 0x8E96A8), Color(hex: 0x565D6E)],
                                               startPoint: .top, endPoint: .bottom), in: Circle())
                    .overlay(Circle().strokeBorder(.white.opacity(0.9), lineWidth: 1.5).padding(-1.5))
                    .shadow(color: Color.adaptive(light: 0x101113, dark: 0x000000)
                        .opacity(colorScheme == .dark ? 0.48 : 0.12), radius: 10, y: 3)
                    .overlay(alignment: .topTrailing) {
                        if compact && RelaySync.shared.lastError != nil {
                            Circle().fill(ArcaTheme.o1).frame(width: 6, height: 6)
                                .allowsHitTesting(false)
                        }
                    }
                if !compact {
                Text(current.displayName)
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    .lineLimit(1)
                Spacer(minLength: 4)
                Image("MacAccountChevron").renderingMode(.template).resizable().scaledToFit()
                    .frame(width: 14, height: 14)
                    .foregroundStyle(ArcaTheme.mute)
                    .accessibilityHidden(true)
                }
            }
            .foregroundStyle(ArcaTheme.ink)
            .frame(maxWidth: compact ? 32 : .infinity, alignment: .leading)
            .padding(.leading, compact ? 0 : 6).padding(.trailing, compact ? 0 : 12)
            .frame(height: compact ? 32 : 40)
            .contentShape(Capsule())
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .arcaInteractiveCursor()
        .menuIndicator(.hidden)
        .help(compact ? RelaySync.shared.lastError.map {
            L("기기끼리 동기화하지 못하고 있어요. (\($0))", "Devices aren't syncing. (\($0))")
        } ?? L("계정 · 기기 및 동기화 상태", "Account · Devices and sync status") : current.displayName)
        .accessibilityValue(compact ? RelaySync.shared.lastError.map {
            L("동기화 오류: \($0)", "Sync error: \($0)")
        } ?? "" : "")
        .popover(isPresented: $showingDevices) {
            MacProfileDevicesCard(showsSyncDetails: true).padding(16).frame(width: 374)
                .background(ArcaTheme.bg)
        }
        .confirmationDialog(L("로그아웃할까요?", "Log out?"), isPresented: $confirmLogout) {
            Button(L("로그아웃하기", "Log out"), role: .destructive) {
                AccountSwitcher.logOutToFreshAccount()
            }
        } message: {
            Text(L("녹음과 기억은 이 계정에 남아요. 이 메뉴에서 언제든 다시 로그인할 수 있어요.",
                   "Your recordings and memory stay in this account. Log back in from this menu anytime."))
        }
        .onAppear { accounts = AccountSwitcher.all; current = AccountSwitcher.current }
    }
}
#endif
