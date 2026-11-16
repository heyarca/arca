#if os(macOS)
import SwiftUI
import AppKit
import SwiftData
import ArcaVoiceKit

struct DayLogView: View {
    @Environment(\.modelContext) private var modelContext
    @Query(filter: #Predicate<RecordingSession> { $0.sourceRaw == "dayLog" },
           sort: \RecordingSession.createdAt, order: .reverse)
    private var digests: [RecordingSession]
    @State private var services = AppServices.shared
    @State private var date = Calendar.current.startOfDay(for: .now)
    @State private var today = Calendar.current.startOfDay(for: .now)
    @State private var pastSummaries: [DayLogAppSummary] = []
    @State private var pastSnapshots: [URL] = []
    @State private var loading = false
    @State private var snapshotImages: [URL: NSImage] = [:]
    let onOpenSession: (RecordingSession) -> Void

    private var engine: DayLogEngine { services.dayLog }
    private var isToday: Bool { Calendar.current.isDateInToday(date) }
    private var visibleSnapshots: [URL] {
        Array((isToday ? engine.todaySnapshots : pastSnapshots).suffix(6))
    }

    var body: some View {
        MacDayContent(date: date, summaries: isToday ? engine.todaySummaries : pastSummaries,
                      snapshots: isToday ? engine.todaySnapshots : pastSnapshots, snapshotImages: snapshotImages,
                      digests: Array(digests.prefix(12)),
                      enabled: engine.isEnabled, snapshotsEnabled: engine.snapshotsEnabled,
                      interval: engine.intervalMin, digestHour: engine.digestHour,
                      permissionNeeded: engine.screenCaptureNeedsPermission,
                      generating: engine.isGenerating, loading: loading, message: engine.statusMessage,
                      previous: { moveDay(-1) }, next: { moveDay(1) },
                      turnOn: { engine.setEnabled(true) }, wrapUp: {
            Task {
                if let session = await engine.generateTodayDigest(context: modelContext) { onOpenSession(session) }
            }
        }, openSession: onOpenSession)
        .onAppear { engine.applySettings(); engine.reloadToday() }
        .onReceive(NotificationCenter.default.publisher(for: .NSCalendarDayChanged)) { _ in
            let wasViewingToday = Calendar.current.isDate(date, inSameDayAs: today)
            today = Calendar.current.startOfDay(for: .now)
            if wasViewingToday { date = today }
            engine.reloadToday()
        }
        .task(id: visibleSnapshots) {
            let urls = visibleSnapshots
            let loaded = await Task.detached {
                urls.compactMap { url -> (URL, Data)? in
                    guard let data = try? Data(contentsOf: url) else { return nil }
                    return (url, data)
                }
            }.value
            guard !Task.isCancelled else { return }
            snapshotImages = Dictionary(uniqueKeysWithValues: loaded.compactMap { url, data in
                NSImage(data: data).map { (url, $0) }
            })
        }
        .task(id: date) {
            guard !isToday else { loading = false; return }
            loading = true
            let selectedDate = date
            let contents = await Task.detached { DayLogEngine.contents(for: selectedDate) }.value
            guard !Task.isCancelled else { return }
            pastSummaries = contents.summaries
            pastSnapshots = contents.snapshots
            loading = false
        }
    }

    private func moveDay(_ offset: Int) {
        guard let next = Calendar.current.date(byAdding: .day, value: offset, to: date),
              next <= Calendar.current.startOfDay(for: .now) else { return }
        pastSummaries = []
        pastSnapshots = []
        loading = !Calendar.current.isDateInToday(next)
        date = next
    }
}

struct MacDayContent: View {
    var date: Date
    var summaries: [DayLogAppSummary]
    var snapshots: [URL]
    var snapshotImages: [URL: NSImage]
    var digests: [RecordingSession]
    var enabled: Bool
    var snapshotsEnabled: Bool
    var interval: Int
    var digestHour: Int
    var permissionNeeded: Bool
    var generating: Bool
    var loading: Bool
    var message: String?
    var previous: () -> Void
    var next: () -> Void
    var turnOn: () -> Void
    var wrapUp: () -> Void
    var openSession: (RecordingSession) -> Void

    private var isToday: Bool { Calendar.current.isDateInToday(date) }
    private var topSummaries: [DayLogAppSummary] { Array(summaries.prefix(8)) }

    var body: some View {
        VStack(spacing: 0) {
            HStack(alignment: .top, spacing: 0) {
                Color.clear.frame(width: 150, height: 43)
                Spacer(minLength: 0)
                ArcaHeaderTitlePill(title: date.formatted(.dateTime.weekday(.wide).month(.abbreviated).day()), desktop: true)
                Spacer(minLength: 0)
                HStack(spacing: 8) {
                    ArcaHeaderRoundButton(symbol: "chevron.left", label: L("이전 날", "Previous day"), desktop: true, action: previous)
                    ArcaHeaderRoundButton(symbol: "chevron.right", label: L("다음 날", "Next day"), desktop: true, action: next)
                        .disabled(isToday)
                }.frame(width: 150, alignment: .trailing)
            }
            .padding(.horizontal, 16).padding(.top, 14).padding(.bottom, 8)
            ScrollView {
                VStack(spacing: 10) {
                    status.padding(.bottom, 6)
                    if let message {
                        Label(message, systemImage: "info.circle")
                            .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.o1)
                    }
                    ViewThatFits(in: .horizontal) {
                        HStack(alignment: .top, spacing: 12) {
                            firstColumn(width: 394)
                            secondColumn(width: 394)
                        }
                        HStack(alignment: .top, spacing: 12) {
                            firstColumn(width: 393.5)
                            secondColumn(width: 393.5)
                        }
                        VStack(spacing: 12) {
                            firstColumn(width: 394)
                            secondColumn(width: 394)
                        }
                    }
                }
                .padding(.horizontal, 16).padding(.top, 8).padding(.bottom, 16)
                .frame(maxWidth: .infinity)
            }
        }
        .foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg)
    }

    private func firstColumn(width: CGFloat) -> some View {
        VStack(spacing: 12) { timeCard; wrapUps }.frame(width: width)
    }

    private func secondColumn(width: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            screenCard
            if isToday {
                ArcaActionCard(caption: L("오늘 지금까지", "Today so far"), symbol: "sunrise", symbolAsset: "MacDaySunrise") {
                    Button(action: enabled ? wrapUp : turnOn) {
                        Group {
                            if generating { Text(L("정리하는 중이에요", "Wrapping up")) }
                            else if !enabled { Text(L("데이 트래커가 꺼져 있어요 · 켜기", "Day Tracker is off · Turn on")) }
                            else { wrapUpLabel }
                        }
                        .frame(maxWidth: .infinity, minHeight: 50)
                        .contentShape(Capsule())
                    }
                    .buttonStyle(.plain).arcaInteractiveCursor().disabled(generating)
                }
                .help(enabled ? L("오늘의 기록을 라이브러리에 저장해요", "Save today's wrap-up in Library")
                      : L("데이 트래커를 켜면 하루를 정리할 수 있어요", "Turn on the Day Tracker to wrap up today"))
            }
        }.frame(width: width, alignment: .leading)
    }

    private var wrapUpLabel: Text {
        let hour = Calendar.current.date(bySettingHour: digestHour, minute: 0, second: 0, of: date) ?? date
        return Text(L("\(hour.formatted(date: .omitted, time: .shortened))에 준비 · ",
                      "Ready at \(hour.formatted(date: .omitted, time: .shortened)) · "))
            .font(ArcaFont.font(15, weight: .regular)).foregroundStyle(ArcaTheme.mute)
            + Text(L("오늘 정리하기", "Wrap up today")).foregroundStyle(ArcaTheme.ink)
    }

    private var status: some View {
        HStack(spacing: 7) {
            Circle().fill(permissionNeeded ? ArcaTheme.o1 : enabled ? ArcaTheme.live : ArcaTheme.mute).frame(width: 7, height: 7)
            Text(isToday ? (permissionNeeded ? L("화면 기록을 허용해주세요", "Allow Screen Recording")
                 : enabled ? L("하루를 기록하고 있어요", "Recording the day") : L("데이 트래커가 꺼져 있어요", "Day Tracker is off"))
                 : date.formatted(date: .abbreviated, time: .omitted))
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
            if isToday && enabled && snapshotsEnabled {
                Text(L("· \(interval)분마다 화면 확인", "· a screen check every \(interval) minutes"))
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15).foregroundStyle(ArcaTheme.mute)
            }
            if !enabled {
                Button(L("켜기", "Turn on"), action: turnOn)
                    .buttonStyle(.plain).foregroundStyle(ArcaTheme.link)
                    .arcaInteractiveCursor()
                    .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
            }
        }
    }

    private var timeCard: some View {
        ArcaInfoCard {
            VStack(alignment: .leading, spacing: 4.67) {
                cardTitle(L("어디에 시간을 썼는지", "Where your time went"), asset: "MacDayChart", detail: isToday ? L("오늘", "Today") : nil)
                if !loading {
                    Text(L("이 맥에서 \(duration(summaries.reduce(0) { $0 + $1.seconds }))",
                           "\(duration(summaries.reduce(0) { $0 + $1.seconds })) on this Mac"))
                        .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
                }
            }
            if loading { ProgressView().frame(maxWidth: .infinity) }
            else if topSummaries.isEmpty {
                emptyLine(L("앱을 옮겨 다니면 여기에 하루의 흐름이 쌓여요.", "Your app switches show up here."))
            } else {
                stackedBar
                VStack(spacing: 0) {
                    ForEach(Array(topSummaries.enumerated()), id: \.element.id) { index, item in
                        HStack(spacing: 10) {
                            Circle().fill(color(at: index)).frame(width: 9, height: 9)
                            Text(item.appName).arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                                .lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
                            Text(duration(minutes: item.minutes)).arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                                .foregroundStyle(ArcaTheme.dim)
                            Text(item.lastActiveAt, format: .dateTime.hour().minute())
                                .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
                                .frame(width: 58, alignment: .trailing)
                        }.frame(height: 32).help(item.appName)
                    }
                }
            }
        }
    }

    private var stackedBar: some View {
        GeometryReader { proxy in
            let total = max(topSummaries.reduce(0) { $0 + $1.seconds }, 1)
            let available = max(proxy.size.width - CGFloat(max(0, topSummaries.count - 1)) * 2, 0)
            let widths = topSummaries.map { max(3, available * CGFloat($0.seconds) / CGFloat(total)) }
            let scale = available / max(widths.reduce(0, +), 1)
            HStack(spacing: 2) {
                ForEach(Array(topSummaries.enumerated()), id: \.element.id) { index, item in
                    RoundedRectangle(cornerRadius: 4).fill(color(at: index)).frame(width: widths[index] * scale)
                        .help("\(item.appName) · \(duration(minutes: item.minutes))")
                }
            }
        }.frame(height: 18)
    }

    private var screenCard: some View {
        ArcaInfoCard {
            cardTitle(L("화면 확인", "Screen checks"), asset: "MacDayScreens",
                      detail: loading ? nil : isToday ? L("오늘 \(snapshots.count)장", "\(snapshots.count) today") : "\(snapshots.count)")
            if loading { ProgressView().frame(maxWidth: .infinity) }
            else if snapshots.isEmpty {
                emptyLine(permissionNeeded
                    ? L("화면 기록을 허용하면 스냅샷이 여기에 쌓여요.", "Allow Screen Recording to collect snapshots here.")
                    : L("기록하는 동안 찍은 화면이 여기에 쌓여요.", "Screen snapshots show up here while recording."))
            } else {
                LazyVGrid(columns: Array(repeating: GridItem(.fixed(112), spacing: 11), count: 3), spacing: 11) {
                    ForEach(Array(snapshots.suffix(6)), id: \.path) { url in
                        Group {
                            if let image = snapshotImages[url] { Image(nsImage: image).resizable().scaledToFill() }
                            else { ArcaTheme.surface2 }
                        }
                        .frame(width: 112, height: 70)
                        .clipShape(RoundedRectangle(cornerRadius: 10))
                        .overlay(RoundedRectangle(cornerRadius: 10).strokeBorder(ArcaTheme.ink.opacity(0.05)))
                    }
                }
            }
            Text(L("이 맥에만 저장하고, 14일 뒤 자동으로 지워요.", "Kept on this Mac. Deleted after 14 days."))
                .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
        }
    }

    private var wrapUps: some View {
        ArcaListCard {
            cardTitle(L("지난 하루 정리", "Past wrap-ups"), asset: "MacDayClock")
                .padding(.horizontal, 18).padding(.top, 21).padding(.bottom, 6)
            if digests.isEmpty {
                emptyLine(L("오늘 정리하기를 누르면 여기에 하루 정리가 쌓여요.", "Tap Wrap up today to save a wrap-up here."))
                    .padding(.horizontal, 18).padding(.bottom, 18)
            } else {
                ForEach(Array(digests.enumerated()), id: \.element.id) { index, session in
                    Button { openSession(session) } label: {
                        ArcaListRow(height: 50, showsSeparator: false) {
                            HStack(spacing: 10) {
                                Image("MacDaySunrise").resizable().renderingMode(.template)
                                    .frame(width: 18, height: 18).foregroundStyle(ArcaTheme.o1)
                                VStack(alignment: .leading, spacing: 0) {
                                    Text(session.title).arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15).lineLimit(1)
                                    Text(session.createdAt.formatted(.dateTime.month(.abbreviated).day()) + " · "
                                         + session.createdAt.formatted(date: .omitted, time: .shortened))
                                        .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.dim)
                                }.frame(maxWidth: .infinity, alignment: .leading)
                                Image(systemName: "chevron.right").font(.system(size: 16)).foregroundStyle(ArcaTheme.mute)
                            }
                        }
                        .contentShape(Rectangle())
                    }.buttonStyle(.plain).arcaInteractiveCursor().help(session.title)
                    if index < digests.count - 1 { Rectangle().fill(ArcaTheme.line).frame(height: 1).padding(.horizontal, 18) }
                }
                Color.clear.frame(height: 8)
            }
        }
    }

    private func cardTitle(_ title: String, asset: String, detail: String? = nil) -> some View {
        HStack(spacing: 8) {
            Image(asset).resizable().renderingMode(.template).frame(width: 20, height: 20)
            Text(title).arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                .lineLimit(1).frame(maxWidth: .infinity, alignment: .leading)
            if let detail { Text(detail).arcaTypography(size: 13, lineHeight: 16, weight: .medium).foregroundStyle(ArcaTheme.dim) }
        }
    }

    private func emptyLine(_ text: String) -> some View {
        Text(text).arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
            .foregroundStyle(ArcaTheme.dim).frame(maxWidth: .infinity, alignment: .leading)
    }

    private func color(at index: Int) -> Color { ArcaTheme.speakerColors[index % ArcaTheme.speakerColors.count] }

    private func duration(_ seconds: Double) -> String {
        duration(minutes: max(0, Int((seconds / 60).rounded())))
    }

    private func duration(minutes: Int) -> String {
        minutes >= 60 ? L("\(minutes / 60)시간 \(minutes % 60)분", "\(minutes / 60) h \(minutes % 60) min")
            : L("\(minutes)분", "\(minutes) min")
    }
}
#endif
