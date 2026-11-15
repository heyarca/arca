#if !os(macOS)
import SwiftUI
import SwiftData
import ArcaVoiceKit

/// 하루 — where the day's time actually went.
///
/// Cross-platform, but honestly asymmetric: the app-switch timeline and the
/// screen snapshots can only be recorded on the Mac, so the iPhone shows the
/// finished day digests that came through the relay and says where they were
/// made. Hiding the whole section on the phone is what made the two apps feel
/// like different products.
struct DayLogView: View {
    @Query(filter: #Predicate<RecordingSession> { $0.sourceRaw == "dayLog" },
           sort: \RecordingSession.createdAt,
           order: .reverse)
    private var digests: [RecordingSession]

    let onOpenSession: (RecordingSession) -> Void


    private var palette: [Color] { ArcaTheme.speakerColors }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 24) {
                header
                recordedOnMacNote
                pastDigestsSection
            }
            .padding(28)
            .frame(maxWidth: 760, alignment: .leading)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(ArcaTheme.spiritNight)
    }

    // MARK: - Header

    private var header: some View {
        HStack(alignment: .center, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                Text(Date.now, format: .dateTime.year().month().day().weekday())
                    .font(.system(.title2, design: .rounded, weight: .bold))
            }
            Spacer()
        }
    }


    /// The iPhone's honest version of the two sections it can't have. Naming the
    /// reason, and what does arrive, is the difference between "one app that
    /// spans my devices" and "the Mac app has more stuff".
    private var recordedOnMacNote: some View {
        VStack(alignment: .leading, spacing: 10) {
            Label(L("타임라인과 스냅샷은 맥이 기록해요", "Your Mac records the timeline and snapshots"),
                  systemImage: "laptopcomputer")
                .font(.system(.callout, design: .rounded, weight: .bold))
            Text(L("앱 사용 시간과 화면은 맥에서만 볼 수 있어서 맥 ARCA가 기록해요. 하루가 끝나면 정리해서 아래에 보내줘요.",
                   "Only your Mac can see app time and your screen, so ARCA on the Mac records them. At the end of the day, it sends a wrap-up below."))
                .font(.system(.caption, design: .rounded))
                .foregroundStyle(.white.opacity(0.62))
                .fixedSize(horizontal: false, vertical: true)
            DevicePresenceBar(compact: true)
        }
        .padding(16)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(.white.opacity(0.05), in: RoundedRectangle(cornerRadius: ArcaRadius.lg))
        .overlay(RoundedRectangle(cornerRadius: ArcaRadius.lg).strokeBorder(.white.opacity(0.06)))
    }

    // MARK: - Shared

    private var pastDigestsSection: some View {
        VStack(alignment: .leading, spacing: 12) {
            sectionTitle(L("지난 하루 정리", "Past daily wrap-ups"), icon: "clock.arrow.circlepath")
            if digests.isEmpty {
                emptyLine(Self.emptyDigestLine)
            } else {
                VStack(spacing: 8) {
                    ForEach(digests.prefix(12)) { session in
                        Button {
                            onOpenSession(session)
                        } label: {
                            HStack {
                                Image(systemName: "sun.horizon.fill")
                                    .foregroundStyle(ArcaTheme.pixel)
                                VStack(alignment: .leading, spacing: 3) {
                                    Text(session.title)
                                        .font(.system(.callout, design: .rounded, weight: .semibold))
                                        .lineLimit(1)
                                    Text(session.createdAt, format: .dateTime.month().day().hour().minute())
                                        .font(.caption)
                                        .foregroundStyle(.white.opacity(0.42))
                                }
                                Spacer()
                                Image(systemName: "chevron.right")
                                    .font(.caption.weight(.bold))
                                    .foregroundStyle(.white.opacity(0.35))
                            }
                            .padding(.vertical, 8)
                        }
                        .buttonStyle(.arcaPress)
                    }
                }
            }
        }
    }

    private static var emptyDigestLine: String {
        return L("맥 ARCA가 하루를 정리하면 여기에 보여요.",
                 "When ARCA on your Mac wraps up a day, it shows up here.")
    }

    private func sectionTitle(_ title: String, icon: String) -> some View {
        Label(title, systemImage: icon)
            .font(.system(.headline, design: .rounded, weight: .bold))
            .foregroundStyle(.white)
    }

    private func emptyLine(_ text: String) -> some View {
        Text(text)
            .font(.system(.callout, design: .rounded))
            .foregroundStyle(.white.opacity(0.48))
            .frame(maxWidth: .infinity, alignment: .leading)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.vertical, 10)
    }

}
#endif
