import SwiftUI
import SwiftData
import ArcaVoiceKit

/// Settings › Storage: what takes space, the audio retention rule, and a
/// button to apply it now.
struct StorageSettingsView: View {
    @Environment(\.modelContext) private var context
    @State private var janitor = StorageJanitor.shared
    @State private var retention = StorageJanitor.shared.retentionDays
    @State private var trimmedNotice: String?

    var body: some View {
        Group {
            #if os(macOS)
            MacStorageSettingsContent(report: janitor.report, retention: $retention,
                isWorking: janitor.isWorking, trimmedNotice: trimmedNotice) {
                let n = janitor.purge(context: context)
                trimmedNotice = L("회의 \(n)개의 오디오를 정리했어요.", "Cleared audio for \(n) meetings.")
            }
            .onChange(of: retention) { _, value in
                janitor.retentionDays = value
                janitor.measure(context: context)
            }
            #else
        Form {
            Section {
                row(L("녹음 오디오", "Recording audio"), StorageJanitor.format(janitor.report.audioBytes),
                    detail: L("\(janitor.report.audioSessions)개 회의", "\(janitor.report.audioSessions) meetings"))
                row(L("하루 기록", "Day logs"), StorageJanitor.format(janitor.report.dayLogBytes), detail: L("14일 동안 보관해요", "Kept for 14 days"))
                row(L("로그", "Logs"), StorageJanitor.format(janitor.report.logBytes), detail: L("1MB가 넘으면 알아서 정리해요", "Trimmed after 1 MB"))
            } header: {
                Text(L("사용 중인 공간", "In use"))
            }
            #if os(iOS)
            .listRowBackground(ArcaTheme.surface)
            #endif

            Section {
                Picker(L("녹음 오디오 보관 기간", "Keep recording audio"), selection: $retention) {
                    ForEach(StorageJanitor.retentionChoices, id: \.self) { days in
                        Text(days == 0 ? L("계속 보관", "Forever") : L("\(days)일", "\(days) days")).tag(days)
                    }
                }
                .onChange(of: retention) { _, value in
                    janitor.retentionDays = value
                    janitor.measure(context: context)
                }
                if janitor.report.purgeableSessions > 0 {
                    HStack {
                        Text(L("지금 정리하면 회의 \(janitor.report.purgeableSessions)개의 오디오 \(StorageJanitor.format(janitor.report.purgeableBytes))를 비울 수 있어요.",
                               "Cleaning now frees \(StorageJanitor.format(janitor.report.purgeableBytes)) of audio across \(janitor.report.purgeableSessions) meetings."))
                            .font(.callout).foregroundStyle(.secondary)
                        Spacer()
                        Button(L("지금 정리하기", "Clean now")) {
                            let n = janitor.purge(context: context)
                            trimmedNotice = L("회의 \(n)개의 오디오를 정리했어요.", "Cleared audio for \(n) meetings.")
                        }
                        .disabled(janitor.isWorking)
                    }
                }
                if let trimmedNotice {
                    Text(trimmedNotice).font(.caption).foregroundStyle(SettingsStatusColor.success)
                }
            } header: {
                Text(L("보관 기간", "Retention"))
            } footer: {
                Text(L("기간이 지나면 오디오 파일만 지워요. 받아쓰기, 요약, 결정, 할 일은 그대로 남아요.",
                       "After this period only the audio is removed. Transcripts, summaries, decisions and to-dos stay."))
            }
            #if os(iOS)
            .listRowBackground(ArcaTheme.surface)
            #endif
        }
        .formStyle(.grouped)
        #if os(iOS)
        .scrollContentBackground(.hidden)
        .background(ArcaTheme.bg)
        #elseif os(macOS)
        .scrollContentBackground(.hidden)
        .background(ArcaTheme.bg)
        #endif
            #endif
        }
        .navigationTitle(L("저장 공간", "Storage"))
        #if os(iOS)
        .navigationBarTitleDisplayMode(.inline)
        #endif
        .task { janitor.measure(context: context) }
    }

    private func row(_ title: String, _ value: String, detail: String) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(title)
                Text(detail).font(.caption).foregroundStyle(.secondary)
            }
            Spacer()
            Text(value).monospacedDigit().foregroundStyle(.secondary)
        }
    }
}

#if os(macOS)
/// Presentation only; the destination owns measuring and cleanup.
struct MacStorageSettingsContent: View {
    let report: StorageJanitor.Report
    @Binding var retention: Int
    let isWorking: Bool
    let trimmedNotice: String?
    let onClean: () -> Void

    var body: some View {
        MacSettingsPage {
            Section {
                usageRow(L("녹음 오디오", "Recording audio"), StorageJanitor.format(report.audioBytes),
                    detail: L("\(report.audioSessions)개 회의", "\(report.audioSessions) meetings"))
                usageRow(L("하루 기록", "Day logs"), StorageJanitor.format(report.dayLogBytes),
                    detail: L("14일 동안 보관해요", "Kept for 14 days"))
                usageRow(L("로그", "Logs"), StorageJanitor.format(report.logBytes),
                    detail: L("1MB가 넘으면 알아서 정리해요", "Trimmed after 1 MB"))
            } header: {
                Text(L("사용 중인 공간", "In use"))
            }
            Section {
                Picker(L("녹음 오디오 보관 기간", "Keep recording audio"), selection: $retention) {
                    ForEach(StorageJanitor.retentionChoices, id: \.self) { days in
                        Text(days == 0 ? L("계속 보관", "Forever") : L("\(days)일", "\(days) days")).tag(days)
                    }
                }
                .macSettingsPicker(L("녹음 오디오 보관 기간", "Keep recording audio"),
                    value: retention == 0 ? L("계속 보관", "Forever") : L("\(retention)일", "\(retention) days"))
                if report.purgeableSessions > 0 {
                    VStack(alignment: .leading, spacing: 12) {
                        Text(L("지금 정리하면 회의 \(report.purgeableSessions)개의 오디오 \(StorageJanitor.format(report.purgeableBytes))를 비울 수 있어요.",
                               "Cleaning now frees \(StorageJanitor.format(report.purgeableBytes)) of audio across \(report.purgeableSessions) meetings."))
                            .arcaTypography(size: 13, lineHeight: 18)
                            .foregroundStyle(ArcaTheme.dim)
                            .fixedSize(horizontal: false, vertical: true)
                        Button(L("지금 정리하기", "Clean now"), action: onClean)
                            .disabled(isWorking)
                    }
                }
                if let trimmedNotice {
                    Text(trimmedNotice)
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(SettingsStatusColor.success)
                        .fixedSize(horizontal: false, vertical: true)
                }
            } header: {
                Text(L("보관 기간", "Retention"))
            } footer: {
                Text(L("기간이 지나면 오디오 파일만 지워요. 받아쓰기, 요약, 결정, 할 일은 그대로 남아요.",
                       "After this period only the audio is removed. Transcripts, summaries, decisions and to-dos stay."))
            }
        }
    }

    private func usageRow(_ title: String, _ value: String, detail: String) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    Text(title)
                    Spacer(minLength: 12)
                    Text(value).monospacedDigit().foregroundStyle(ArcaTheme.mute)
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text(title)
                    Text(value).monospacedDigit().foregroundStyle(ArcaTheme.mute)
                }
            }
            Text(detail).arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)
        }
    }
}
#endif
