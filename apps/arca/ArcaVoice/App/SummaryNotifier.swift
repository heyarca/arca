import Foundation
import UserNotifications
import ArcaVoiceKit

/// Closes the capture loop for the user: when a recording finishes its
/// quality pass, say so — a system notification (banner, top-right on macOS,
/// lock screen / island on iOS) plus the Mac notch celebration.
@MainActor
enum SummaryNotifier {
    /// Ask once, lazily, right before the first notification would show.
    private static func ensurePermission() async -> Bool {
        let center = UNUserNotificationCenter.current()
        let settings = await center.notificationSettings()
        switch settings.authorizationStatus {
        case .authorized, .provisional:
            return true
        case .notDetermined:
            // Never over the onboarding screens — one ask per screen.
            guard UserDefaults.standard.bool(forKey: "onboarded") else { return false }
            return (try? await center.requestAuthorization(options: [.alert, .sound, .badge])) ?? false
        default:
            return false
        }
    }

    static func summaryReady(record: RecordingSession, notes: MeetingNotes) {
        let title = record.title
        let actionCount = notes.actionItems.count
        let uid = record.directoryName
        let awaitingApproval = record.note.map { MeetingShare.sentDate(of: $0) == nil } ?? true

        Task { @MainActor in
            #if os(macOS)
            AppServices.shared.notch.celebrate(L("회의록이 준비됐어요: \(title)", "Notes are ready: \(title)"))
            #endif
            guard await ensurePermission() else { return }
            let content = UNMutableNotificationContent()
            // First line is the gist — a notification is read once, at a glance.
            let gist = notes.summaryMarkdown
                .split(whereSeparator: \.isNewline).first
                .map { String($0.prefix(90)) } ?? title
            #if os(iOS)
            // The tap opens the meeting at its "승인하고 보내기" card.
            content.title = awaitingApproval
                ? L("회의록이 준비됐어요. 승인하면 보내요", "Notes ready. Approve to send")
                : title
            content.body = awaitingApproval ? "\(title)\n\(gist)" : gist
            #else
            content.title = title
            content.body = actionCount > 0
                ? gist + L("\n할 일이 \(actionCount)개 있어요. 대신 할 수 있는 일은 물어볼게요.", "\n\(actionCount) to-dos. I'll ask about the ones I can do for you.")
                : gist
            #endif
            content.sound = .default
            content.userInfo = ["sessionUID": uid]
            let request = UNNotificationRequest(
                identifier: "summary-\(uid)", content: content, trigger: nil)
            try? await UNUserNotificationCenter.current().add(request)
        }
    }

    /// A meeting's deadline, ahead of time: 9 a.m. the day before and the day
    /// of. The best thing ARCA can do is keep the user from missing it.
    /// ponytail: not cancelled when the task is finished early; add removal
    /// by `deadline-<uid>` ids if that turns into noise.
    static func scheduleDeadline(for task: TodoTask) {
        guard let due = task.dueAt else { return }
        let title = task.title
        let uid = task.uid.uuidString
        Task { @MainActor in
            guard await ensurePermission() else { return }
            let calendar = Calendar.current
            let dueDay = calendar.startOfDay(for: due)
            for (offset, label) in [(-1, L("내일이 마감이에요", "Due tomorrow")), (0, L("오늘이 마감이에요", "Due today"))] {
                guard let day = calendar.date(byAdding: .day, value: offset, to: dueDay),
                      let fire = calendar.date(bySettingHour: 9, minute: 0, second: 0, of: day),
                      fire > .now else { continue }
                let content = UNMutableNotificationContent()
                content.title = label
                content.body = title
                content.sound = .default
                let trigger = UNCalendarNotificationTrigger(
                    dateMatching: calendar.dateComponents([.year, .month, .day, .hour, .minute], from: fire),
                    repeats: false)
                try? await UNUserNotificationCenter.current().add(
                    UNNotificationRequest(identifier: "deadline-\(uid)-\(offset)", content: content, trigger: trigger))
            }
        }
    }

    /// "처리했어요" — a delegated task finished while the user was elsewhere.
    static func taskHandled(title: String, needsReview: Bool) {
        Task { @MainActor in
            guard await ensurePermission() else { return }
            let content = UNMutableNotificationContent()
            content.title = needsReview ? L("초안을 써뒀어요. 확인해주세요.", "Your draft is ready to review") : L("처리했어요", "Done for you")
            content.body = title
            content.sound = .default
            let request = UNNotificationRequest(identifier: "task-\(UUID().uuidString)", content: content, trigger: nil)
            try? await UNUserNotificationCenter.current().add(request)
        }
    }

    /// Audio has been down for a while mid-recording. The recording itself is
    /// still running and reconnecting — this is so it never dies quietly in a
    /// pocket. Scheduled with a system trigger rather than an in-process timer:
    /// with the mic down iOS may suspend the app, and the notice must still
    /// arrive. Cancelled the moment audio is back or the user stops, so a blip
    /// that heals within `delay` never buzzes the phone.
    static func recordingPaused(after delay: TimeInterval) {
        recordingPausedWanted = true
        Task { @MainActor in
            // Audio may come back while the permission check is in flight.
            guard await ensurePermission(), recordingPausedWanted else { return }
            let content = UNMutableNotificationContent()
            content.title = L("녹음이 잠깐 멈췄어요", "Recording paused for a moment")
            content.body = L("다시 붙이는 중이에요. 지금까지 녹음은 저장돼 있어요.",
                             "Reconnecting. Everything so far is saved.")
            content.sound = .default
            try? await UNUserNotificationCenter.current().add(
                UNNotificationRequest(identifier: recordingPausedID, content: content,
                                      trigger: UNTimeIntervalNotificationTrigger(timeInterval: delay, repeats: false)))
        }
    }

    static func clearRecordingPaused() {
        recordingPausedWanted = false
        let center = UNUserNotificationCenter.current()
        center.removeDeliveredNotifications(withIdentifiers: [recordingPausedID])
        center.removePendingNotificationRequests(withIdentifiers: [recordingPausedID])
    }

    private static let recordingPausedID = "recording-paused"
    private static var recordingPausedWanted = false

    static func processingFailed(record: RecordingSession, message: String) {
        let title = record.title
        let uid = record.directoryName
        Task { @MainActor in
            guard await ensurePermission() else { return }
            let content = UNMutableNotificationContent()
            content.title = L("녹음은 저장했지만 정리하지 못했어요", "Recording saved, but I couldn't write it up")
            content.body = "\(title): \(message)"
            content.sound = .default
            content.userInfo = ["sessionUID": uid]
            try? await UNUserNotificationCenter.current().add(
                UNNotificationRequest(identifier: "summary-fail-\(uid)", content: content, trigger: nil))
        }
    }
}
