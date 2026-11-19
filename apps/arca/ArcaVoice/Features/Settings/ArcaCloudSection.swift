import SwiftUI
import ArcaVoiceKit

#if os(macOS)
import AppKit
#elseif os(iOS)
import UIKit
#endif

extension Notification.Name {
    /// Web onboarding deep-linked back in (`arca://linked`). The ARCA Cloud
    /// section refetches on this rather than making the user close and reopen
    /// 설정 to see that the link they just made took.
    static let arcaCloudLinked = Notification.Name("arca.cloudLinked")
}

/// "ARCA Cloud" in 설정 — the app's half of the account link.
///
/// The web can't reach into the app to fetch a code, and the app can't create
/// an account (that's a browser flow, with email and OAuth in it). So the join
/// is a copy-paste: this section shows the device token, onboarding consumes
/// it, and `arca://linked` tells the app to look again.
///
/// Nothing here is load-bearing for recording. If the cloud is unreachable, the
/// deploy doesn't serve these routes, or the deployment has no device secret,
/// the whole section settles on 연결 안 됨 and the app carries on exactly as
/// before — so this must never be the reason someone can't record a meeting.
struct ArcaCloudSection: View {
    @State private var code: String?
    @State private var status: ArcaCloudAccount.LinkStatus?
    @State private var loading = true
    @State private var copied = false
    @State private var triedCreatingCode = false

    var body: some View {
        Group {
        #if os(macOS)
        MacSettingsCloudSection(isFreeTier: ArcaCloud.isFreeTier, code: code,
            status: status, loading: loading, copied: copied,
            plan: status?.plan.map(planLabel), footer: footer,
            onCopy: copy, onOpen: { openExternal(ArcaCloudAccount.onboardingURL) },
            onGenerateCode: generateCode)
        #else
        Section {
            if ArcaCloud.isFreeTier {
                Label(L("무료 크레딧으로 쓰고 있어요 (THE ZONE 제공, Claude Sonnet)", "Using free credits (from THE ZONE, Claude Sonnet)"),
                      systemImage: "gift.fill")
                    .foregroundStyle(ArcaTheme.o1)
            }
            statusRow

            if let code {
                codeRow(code)
                Button {
                    openExternal(ArcaCloudAccount.onboardingURL)
                } label: {
                    Label(L("계정 연결 페이지 열기", "Open account linking"), systemImage: "safari")
                }
            } else if !loading {
                Button(L("기기 연결 코드 만들기", "Generate device link code"), action: generateCode)
            }

            if let status, status.linked {
                if let sessions = status.sessionCount {
                    LabeledContent("기록한 회의", value: "\(sessions)회")
                }
                if let hours = status.audioHours {
                    LabeledContent("전사한 시간", value: String(format: "%.1f시간", hours))
                }
            }
        } header: {
            Text("Arca Cloud")
        } footer: {
            Text(footer)
        }
        #endif
        }
        .task { await load() }
        .onReceive(NotificationCenter.default.publisher(for: .arcaCloudLinked)) { _ in
            Task { await load() }
        }
    }

    #if !os(macOS)
    @ViewBuilder
    private var statusRow: some View {
        if loading {
            HStack(spacing: 8) {
                ProgressView()
                    .controlSize(.small)
                Text("확인하는 중이에요")
                    .foregroundStyle(.secondary)
            }
        } else if let status, status.linked {
            VStack(alignment: .leading, spacing: 4) {
                Label("연결됨", systemImage: "checkmark.seal.fill")
                    .foregroundStyle(SettingsStatusColor.success)
                if let email = status.email {
                    Text(email)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                if let plan = status.plan {
                    Text(planLabel(plan))
                        .font(.caption.weight(.semibold))
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(.secondary.opacity(0.14), in: Capsule())
                }
            }
        } else if status != nil {
            Label("연결 안 됨", systemImage: "circle.dashed")
                .foregroundStyle(.secondary)
        } else if code == nil, !triedCreatingCode {
            Label(L("연결 안 됨", "Not linked"), systemImage: "circle.dashed").foregroundStyle(.secondary)
        } else {
            Label(L("연결할 수 없어요", "Couldn't connect"), systemImage: "wifi.slash").foregroundStyle(.secondary)
        }
    }

    private func codeRow(_ code: String) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("기기 연결 코드")
                .font(.caption)
                .foregroundStyle(.secondary)
            HStack(spacing: 8) {
                Text(code)
                    .font(.system(.caption, design: .monospaced))
                    .textSelection(.enabled)
                    .lineLimit(2)
                    .truncationMode(.middle)
                Spacer(minLength: 8)
                Button {
                    copy(code)
                } label: {
                    Label(copied ? "복사했어요" : "복사하기", systemImage: copied ? "checkmark" : "doc.on.doc")
                        .labelStyle(.titleAndIcon)
                }
                .buttonStyle(.bordered)
            }
        }
    }

    #endif
    private var footer: String {
        if let status, status.linked {
            return "이 기기는 Arca Cloud 계정에 연결돼 있어요. 사용량은 계정 기준으로 모아요."
        }
        if code == nil {
            return L("계정을 연결하려면 이 기기 전용 코드를 만드세요. 연결하지 않아도 녹음과 기기 받아쓰기는 할 수 있어요.",
                     "Generate this device's link code to connect an account. Recording and on-device transcription work without a link.")
        }
        return "온보딩을 열고 로그인한 뒤 기기 연결 단계에서 위 코드를 붙여 넣으면 연결돼요. 이 기기 전용 코드라서 다른 사람과 나누면 안 돼요."
    }

    /// Matches the published tiers on the pricing page.
    private func planLabel(_ plan: String) -> String {
        switch plan {
        case "free": return "Companion"
        case "pro": return "Second Self"
        case "team": return "ZONE for Teams"
        default: return plan
        }
    }

    private func load() async {
        guard !SidebarFixtureMode.isActive else { loading = false; return }
        loading = true
        code = ArcaCloudAccount.storedToken
        status = await ArcaCloudAccount.refreshLinkStatus()
        loading = false
    }

    private func generateCode() {
        guard !loading, !SidebarFixtureMode.isActive else { return }
        loading = true
        triedCreatingCode = true
        Task {
            _ = await ArcaCloudAccount.linkCode()
            await load()
        }
    }

    private func copy(_ text: String) {
        #if os(macOS)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        #elseif os(iOS)
        UIPasteboard.general.string = text
        UINotificationFeedbackGenerator().notificationOccurred(.success)
        #endif
        copied = true
        Task {
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }

    private func openExternal(_ url: URL) {
        #if os(macOS)
        NSWorkspace.shared.open(url)
        #elseif os(iOS)
        UIApplication.shared.open(url)
        #else
        _ = url
        #endif
    }
}
#if os(macOS)
/// Service-free presentation; account loading and copy/open actions stay with the caller.
struct MacSettingsCloudSection: View {
    let isFreeTier: Bool
    let code: String?
    let status: ArcaCloudAccount.LinkStatus?
    let loading: Bool
    let copied: Bool
    let plan: String?
    let footer: String
    let onCopy: (String) -> Void
    let onOpen: () -> Void
    var onGenerateCode: (() -> Void)? = nil

    var body: some View {
        Section {
            if isFreeTier {
                Label(L("무료 크레딧으로 쓰고 있어요 (THE ZONE 제공, Claude Sonnet)", "Using free credits (from THE ZONE, Claude Sonnet)"),
                      systemImage: "gift.fill")
                    .foregroundStyle(ArcaTheme.o1)
            }
            statusRow
            if let code {
                VStack(alignment: .leading, spacing: 8) {
                    Text("기기 연결 코드")
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                    Text(code)
                        .font(.system(size: 13, design: .monospaced))
                        .textSelection(.enabled)
                        .lineLimit(2).truncationMode(.middle)
                        .frame(maxWidth: .infinity, alignment: .leading)
                    Button { onCopy(code) } label: {
                        Label(copied ? "복사했어요" : "복사하기", systemImage: copied ? "checkmark" : "doc.on.doc")
                            .labelStyle(.titleAndIcon)
                    }
                }
                Button(action: onOpen) { Label(L("계정 연결 페이지 열기", "Open account linking"), systemImage: "safari") }
            } else if !loading, let onGenerateCode {
                Button(L("기기 연결 코드 만들기", "Generate device link code"), action: onGenerateCode)
            }
            if let status, status.linked {
                if let sessions = status.sessionCount {
                    LabeledContent("기록한 회의", value: "\(sessions)회")
                }
                if let hours = status.audioHours {
                    LabeledContent("전사한 시간", value: String(format: "%.1f시간", hours))
                }
            }
        } header: {
            Text("Arca Cloud")
        } footer: {
            Text(footer)
        }
    }

    @ViewBuilder private var statusRow: some View {
        if loading {
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("확인하는 중이에요").foregroundStyle(ArcaTheme.dim)
            }
        } else if let status, status.linked {
            VStack(alignment: .leading, spacing: 6) {
                Label("연결됨", systemImage: "checkmark.seal.fill").foregroundStyle(SettingsStatusColor.success)
                if let email = status.email {
                    Text(email).arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                }
                if let plan {
                    Text(plan).arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                        .padding(.horizontal, 8).padding(.vertical, 4)
                        .background(ArcaTheme.surface2, in: Capsule())
                }
            }
        } else if status != nil || code == nil {
            Label(L("연결 안 됨", "Not linked"), systemImage: "circle.dashed").foregroundStyle(ArcaTheme.dim)
        } else {
            Label("연결할 수 없어요", systemImage: "wifi.slash").foregroundStyle(ArcaTheme.dim)
        }
    }
}
#endif
