#if os(iOS)
import Foundation
@preconcurrency import ActivityKit
import ArcaVoiceKit
import UIKit

/// Owns ARCA's Live Activity. Ambient "companion" presence starts when the
/// app comes to the foreground and switches into "recording" mode during a
/// session.
///
/// The rule that keeps the Lock Screen honest: a "recording" face may only
/// exist while the coordinator is really recording. Stopping *ends* every
/// recording activity with `.immediate` instead of updating it back to the
/// companion — an update to an activity iOS already ended (the 8-hour cap) is
/// silently dropped, and that left a stop button and a counting timer on the
/// Lock Screen hours after the recording ended.
@MainActor
final class RecordingActivityController {
    static let shared = RecordingActivityController()

    private var activity: Activity<RecordingActivityAttributes>?
    private var noteTask: Task<Void, Never>?
    /// Updates run one after another. Fired as independent tasks, a late
    /// "recording · 12 segments" could land after "recording stopped".
    private var chain: Task<Void, Never>?
    /// Last time the recording face's stale date was pushed forward.
    private var lastHeartbeat: Date = .distantPast
    /// Keeps the recording face fresh through silence (no segments, no
    /// updates). If the app dies, the face goes stale instead of counting on.
    private var heartbeatTask: Task<Void, Never>?
    private var lastRequestAttempt: Date = .distantPast

    private func startHeartbeat() {
        heartbeatTask?.cancel()
        heartbeatTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(LiveActivityPlanner.recordingHeartbeat))
                guard !Task.isCancelled, let self else { return }
                let coordinator = AppServices.shared.coordinator
                guard coordinator.phase == .recording, let startedAt = coordinator.startedAt else {
                    // Stopped without telling us: clear the face.
                    await self.end()
                    return
                }
                self.update(startedAt: startedAt, segmentCount: coordinator.finalizedSegments.count,
                            isPaused: coordinator.captureHealth != .capturing, force: true)
            }
        }
    }

    /// `alert` expands the island (and lights the Lock Screen) for this update.
    private func send(_ state: RecordingActivityAttributes.ContentState, alert: String? = nil) {
        let previous = chain
        let target = activity
        chain = Task { @MainActor in
            await previous?.value
            guard !Task.isCancelled, let target, Self.isAlive(target) else { return }
            await target.update(ActivityContent(
                state: state, staleDate: LiveActivityPlanner.staleDate(recording: state.isRecording)),
                alertConfiguration: alert.map { Self.alert($0) })
        }
    }

    private static func alert(_ body: String) -> AlertConfiguration {
        AlertConfiguration(title: "Arca", body: LocalizedStringResource(stringLiteral: body), sound: .default)
    }

    /// A recording started without the app on screen (Action Button, Control,
    /// Back Tap): pop the island open once so the user sees it took.
    func announceListening() {
        guard let activity, Self.isAlive(activity), activity.content.state.isRecording else { return }
        send(activity.content.state, alert: L("Arca가 듣고 있어요!", "Arca is listening!"))
    }

    private static func isAlive(_ activity: Activity<RecordingActivityAttributes>) -> Bool {
        activity.activityState == .active || activity.activityState == .stale
    }

    /// Rotates the resting pose while the app is alive.
    private var poseTask: Task<Void, Never>?

    private func resting(detail: String? = nil) -> RecordingActivityAttributes.ContentState {
        RecordingActivityAttributes.ContentState(mode: "companion", startedAt: .now,
                                                 detail: detail, pose: Self.pose())
    }

    /// Meals at meal times, sleep at night, mostly work in work hours.
    static func pose(at date: Date = .now) -> String {
        let hour = Calendar.current.component(.hour, from: date)
        switch hour {
        case 0..<7: return "sleep"
        case 7..<9, 12..<13, 18..<20: return Bool.random() ? "meal" : ["code", "music"].randomElement()!
        case 9..<18: return ["code", "code", "music", "stretch", "tv"].randomElement()!
        default: return ["tv", "music", "stretch", "sleep"].randomElement()!
        }
    }

    /// Called from the background refresh too: each wake, a new pose — and a
    /// chance to clear a recording face nothing is recording behind.
    func refreshPose() {
        reconcile()
        guard let activity, !activity.content.state.isRecording,
              activity.content.state.detail == nil else { return }
        send(resting())
    }

    private func startPoseLoop() {
        guard poseTask == nil else { return }
        poseTask = Task { @MainActor [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(25))
                self?.refreshPose()
            }
        }
    }

    /// The source of truth for "recording": the coordinator, not the island.
    private var isActuallyRecording: Bool { AppServices.shared.coordinator.phase == .recording }

    /// Matches what iOS shows to what is really happening: keeps at most one
    /// live activity, ends every other one at once (orphans from an earlier
    /// run, activities iOS already ended but still shows on the Lock Screen,
    /// a recording face with nothing recording).
    @discardableResult
    func reconcile() -> LiveActivityPlanner.Plan {
        let all = Activity<RecordingActivityAttributes>.activities
        var snapshots = all.map {
            LiveActivityPlanner.Snapshot(id: $0.id, isAlive: Self.isAlive($0),
                                         isRecording: $0.content.state.isRecording)
        }
        // Our own handle may not be in the system list yet (just requested).
        if let current = activity, !snapshots.contains(where: { $0.id == current.id }) {
            snapshots.insert(.init(id: current.id, isAlive: Self.isAlive(current),
                                   isRecording: current.content.state.isRecording), at: 0)
        }
        let plan = LiveActivityPlanner.reconcile(snapshots, actuallyRecording: isActuallyRecording)
        var byID: [String: Activity<RecordingActivityAttributes>] = [:]
        for item in all { byID[item.id] = item }
        if let current = activity { byID[current.id] = current }
        for id in plan.end {
            guard let doomed = byID[id] else { continue }
            Task { await doomed.end(ActivityContent(state: Self.endedState, staleDate: nil),
                                    dismissalPolicy: .immediate) }
        }
        if !plan.end.isEmpty { DebugTrace.log("record: live activity — ended \(plan.end.count) stale/orphan") }
        activity = plan.keep.flatMap { byID[$0] }
        return plan
    }

    /// What an activity shows in the instant before it disappears.
    private static var endedState: RecordingActivityAttributes.ContentState {
        RecordingActivityAttributes.ContentState(mode: "companion", startedAt: .now)
    }

    /// Ambient presence — call whenever the app becomes active.
    func startCompanion() {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        reconcile()
        startPoseLoop()
        let coordinator = AppServices.shared.coordinator
        let state = isActuallyRecording
            ? RecordingActivityAttributes.ContentState(
                mode: "recording", startedAt: coordinator.startedAt ?? .now,
                isPaused: coordinator.captureHealth != .capturing)
            : resting()
        if activity != nil {
            send(state)
            return
        }
        request(state, title: "Arca")
    }

    private func request(_ state: RecordingActivityAttributes.ContentState, title: String) {
        do {
            activity = try Activity.request(
                attributes: RecordingActivityAttributes(title: title),
                content: .init(state: state, staleDate: LiveActivityPlanner.staleDate(recording: state.isRecording)))
            if state.isRecording { lastHeartbeat = .now }
        } catch {
            // Background launches can't request; the next foreground will.
            DebugTrace.log("record: live activity request failed — \(error)")
        }
    }

    func start(title: String, startedAt: Date) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        reconcile()
        let state = RecordingActivityAttributes.ContentState(mode: "recording", startedAt: startedAt)
        lastHeartbeat = .now
        startHeartbeat()
        // iOS ends an activity 8 hours after it was *requested*, and the
        // companion may have been up since the morning — a recording that
        // reused it lost its island mid-meeting and left a frozen face on
        // the Lock Screen. In the foreground, give the recording a fresh one.
        if UIApplication.shared.applicationState == .active {
            let previous = Activity<RecordingActivityAttributes>.activities
            activity = nil
            request(state, title: title)
            if let fresh = activity {
                for old in previous where old.id != fresh.id {
                    Task { await old.end(nil, dismissalPolicy: .immediate) }
                }
                return
            }
            reconcile()
        }
        if activity != nil {
            send(state)
        } else {
            request(state, title: title)
        }
    }

    func update(startedAt: Date, segmentCount: Int, isPaused: Bool = false, force: Bool = false) {
        guard isActuallyRecording else { return }
        if activity == nil || !(activity.map(Self.isAlive) ?? false) { reconcile() }
        if activity == nil {
            // iOS ended ours (8-hour cap) mid-recording. Requests only work
            // in the foreground, so try at most once a minute.
            guard Date.now.timeIntervalSince(lastRequestAttempt) > 60 else { return }
            lastRequestAttempt = .now
            request(RecordingActivityAttributes.ContentState(
                mode: "recording", startedAt: startedAt, isPaused: isPaused,
                segmentCount: segmentCount), title: "Arca")
            return
        }
        // Each update pushes the stale date out, so only send them when
        // something visible changed or the heartbeat is due.
        let due = Date.now.timeIntervalSince(lastHeartbeat) >= LiveActivityPlanner.recordingHeartbeat
        let pausedChanged = activity?.content.state.isPaused != isPaused
        guard force || due || pausedChanged || segmentCount % 5 == 0 else { return }
        lastHeartbeat = .now
        send(RecordingActivityAttributes.ContentState(
            mode: "recording", startedAt: startedAt, isPaused: isPaused,
            segmentCount: segmentCount))
    }

    /// A transient life sign in the island while ARCA works — reverts to the
    /// resting line after `seconds`. No-op during a recording.
    func note(_ text: String, for seconds: TimeInterval = 10, alert: Bool = false) {
        guard ActivityAuthorizationInfo().areActivitiesEnabled else { return }
        reconcile()
        if activity == nil { startCompanion() }
        guard let activity, !activity.content.state.isRecording else { return }
        noteTask?.cancel()
        send(resting(detail: String(text.prefix(80))), alert: alert ? String(text.prefix(80)) : nil)
        noteTask = Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(seconds))
            guard !Task.isCancelled,
                  let activity = self?.activity,
                  !activity.content.state.isRecording else { return }
            if let state = self?.resting() { self?.send(state) }
        }
    }

    /// Recording finished: every recording face leaves the Lock Screen and
    /// the island now, whatever state iOS thinks it is in. The companion
    /// comes back on the next foreground (`startCompanion`). Awaitable so a
    /// stop from the island can keep the process alive until it's done.
    func end() async {
        noteTask?.cancel()
        heartbeatTask?.cancel()
        heartbeatTask = nil
        let pending = chain
        chain = nil
        pending?.cancel()
        var targets = Activity<RecordingActivityAttributes>.activities
        if let current = activity, !targets.contains(where: { $0.id == current.id }) {
            targets.append(current)
        }
        activity = nil
        for target in targets where target.content.state.isRecording || target.activityState == .ended {
            await target.end(ActivityContent(state: Self.endedState, staleDate: nil),
                             dismissalPolicy: .immediate)
        }
        // A resting companion left alive stays; in the foreground a fresh one
        // comes back right away, otherwise on the next foreground.
        reconcile()
        DebugTrace.log("record: live activity ended (\(targets.count) checked)")
        if UIApplication.shared.applicationState == .active { startCompanion() }
    }

    /// Fully dismiss every ARCA activity.
    func endAll() async {
        let targets = Activity<RecordingActivityAttributes>.activities
        activity = nil
        for target in targets { await target.end(nil, dismissalPolicy: .immediate) }
    }
}
#endif
