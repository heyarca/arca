#if DEBUG && os(macOS)
import AppKit
import SwiftUI
import SwiftData
import ArcaVoiceKit

@MainActor
enum NotchCraftPreviews {
    private static let schema = Schema([RecordingSession.self, AudioAsset.self, StoredSegment.self,
        SpeakerRecord.self, SessionNote.self, TodoTask.self, TaskStep.self,
        ChatLogEntry.self, MemoryFact.self, ReplyProposal.self, ActionProposal.self])
    private static let container = try! ModelContainer(for: schema,
        configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))
    private static let emptyContainer = try! ModelContainer(for: schema,
        configurations: ModelConfiguration(schema: schema, isStoredInMemoryOnly: true))

    static func render(to directory: URL) {
        let entries = [
            ChatLogEntry(role: "user", text: "Send Rowan the recap and the deck from today’s call."),
            ChatLogEntry(role: "assistant", text: "I drafted it from what you promised at 14:32.")
        ]
        entries.forEach { container.mainContext.insert($0) }
        let task = TodoTask(title: "Contract draft from Rowan", source: "preview")
        task.state = .needsUser
        container.mainContext.insert(task)
        let proposal = ReplyProposal(source: "gmail", channel: "rowan@example.invalid",
            author: "Rowan", original: "Please send the fictional recap.", draft: "Here is the Juniper recap.")
        proposal.question = "Email to Rowan"
        container.mainContext.insert(proposal)
        try? container.mainContext.save()
        let geometry = NotchWindowController.NotchGeometry(notchWidth: 200, notchHeight: 32, hasNotch: true)
        for key in ["idle", "recording", "prompt", "dashboard", "chat", "long", "korean", "error", "empty",
                    "menu", "screenshot", "celebrate", "drop", "external-idle", "external-recording", "external-dashboard"] {
            let agent = NotchAgent()
            let coordinator = RecordingCoordinator()
            if key == "recording" || key == "external-recording" { coordinator.prepareInertRecordingPreview() }
            if key == "menu" { agent.toggleMenu() }
            if key == "screenshot" { agent.offerScreenshot(URL(fileURLWithPath: "/tmp/fictional-preview.png")) }
            if key == "celebrate" { agent.celebrate("Juniper recap") }
            if key == "drop" { agent.setDropTargeting(true) }
            if key == "prompt" { agent.offerMeeting(label: "Juniper") }
            if key == "dashboard" || key == "empty" || key == "external-dashboard" { agent.hoverOpen() }
            if key == "error" { agent.showNotice("Couldn’t read the screenshot. Check your connection and try again.") }
            if ["chat", "long", "korean"].contains(key) {
                agent.startBlankChat()
                let text = key == "korean" ? "오늘 회의 내용을 정리하고 다음 주까지 검토할 계약서 초안을 찾아주세요."
                    : key == "long" ? String(repeating: "Fictional transcript: the Juniper team will review the proposal before the next meeting. ", count: 8)
                    : "Fictional recap ready for review. Nothing was sent."
                agent.chat?.restore(from: [ChatLogEntry(role: "user", text: text)])
            }
            let data = key == "empty" ? emptyContainer : container
            let height: CGFloat = ["idle", "recording"].contains(key) ? 96 : key == "prompt" ? 150 : 560
            let sceneGeometry = key.hasPrefix("external-")
                ? NotchWindowController.NotchGeometry(notchWidth: 180, notchHeight: 0, hasNotch: false) : geometry
            for scheme in [ColorScheme.light, .dark] {
                let view = ZStack(alignment: .top) {
                    desktop(scheme)
                    NotchView(agent: agent, coordinator: coordinator, geometry: sceneGeometry)
                        .modelContainer(data).environment(\.colorScheme, .dark)
                }
                capture(view, size: NSSize(width: 1512, height: height),
                        to: directory.appendingPathComponent("mac-notch-\(key)-\(scheme == .light ? "light" : "dark").png"))
            }
        }
        let briefing = AmbientOps.Briefing(today: ["Review the email to Rowan", "Friday follow-up, 10:00"],
            asks: ["Rowan: contract feedback"], done: ["Project call recorded", "Recap saved"],
            generatedAt: Date(timeIntervalSince1970: 1_794_571_200))
        let usage = AIUsageSnapshot(items: [
            AIUsageItem(id: "codex", name: "Codex", connectionLabel: "Fictional fixture",
                weeklyLabel: "1.1M tok / 7d", remainingLabel: "Quota not shown", tint: ArcaTheme.ember),
            AIUsageItem(id: "claude", name: "Claude", connectionLabel: "Fictional fixture",
                weeklyLabel: "720K tok / 7d", remainingLabel: "Balance not shown", tint: ArcaTheme.ember)
        ], updatedAt: briefing.generatedAt)
        for scheme in [ColorScheme.light, .dark] {
            capture(ZStack(alignment: .top) {
                desktop(scheme)
                NotchDashboardLayout {
                    NotchDashboardHeader(score: 82, isLive: false, vitalsTooltip: "Fictional fixture",
                        zone: AppServices.shared.zone, onRecord: {}, onOpen: {})
                } chat: {
                    VStack(spacing: 10) {
                        NotchBriefingCard(briefing: briefing, isBriefing: false, error: nil, generate: {})
                        VStack(spacing: 8) {
                            NotchLogRow(text: entries[0].text, isUser: true)
                            NotchLogRow(text: entries[1].text, isUser: false)
                        }
                        Spacer(minLength: 0)
                        NotchChatComposer(startChat: {}, startRecording: {})
                    }
                } needsYou: {
                    TodoColumn()
                } footer: {
                    HStack(spacing: 8) {
                        AIUsageMeter(snapshot: usage)
                        Spacer()
                        Label("Synced 2 min ago", systemImage: "arrow.triangle.2.circlepath")
                            .arcaTypography(size: 12, lineHeight: 16).foregroundStyle(ArcaTheme.mute)
                    }
                }
                .padding(.top, 34)
                .frame(width: 940, height: 500)
                .background(.black, in: UnevenRoundedRectangle(bottomLeadingRadius: 26, bottomTrailingRadius: 26))
                .modelContainer(container)
            }, size: NSSize(width: 1512, height: 560),
                to: directory.appendingPathComponent("mac-notch-dashboard-fixture-\(scheme == .light ? "light" : "dark").png"))
        }
        let detailTask = TodoTask(title: "Review Juniper’s fictional contract", source: "preview")
        detailTask.autonomyRationale = "This fictional contract needs your review."
        detailTask.state = .needsUser
        let detailReply = ReplyProposal(source: "gmail", channel: "rowan@example.invalid",
            author: "Rowan", original: "Please review the fictional recap before sending.",
            draft: "Here is the Juniper recap. Please review the attached fictional notes.")
        detailReply.question = "Reply to Rowan?"
        detailReply.attachmentName = "Fictional notes.txt"
        detailReply.attachmentPath = "/tmp/fictional-notes.txt"
        container.mainContext.insert(detailTask)
        container.mainContext.insert(detailReply)
        try? container.mainContext.save()
        let detailScenes: [(String, AnyView)] = [
            ("task", AnyView(TodoTaskRow(task: detailTask, level: .readOnly))),
            ("reply", AnyView(ReplyApprovalRow(proposal: detailReply)))
        ]
        for (key, content) in detailScenes {
            // The native multiline draft field clamps its height in a deferred layout.
            capture(ScrollView {
                VStack(alignment: .leading, spacing: 12) { content }.padding(16)
            }.modelContainer(container).foregroundStyle(ArcaTheme.ink).background(ArcaTheme.bg),
                size: NSSize(width: 440, height: 400), settleNativeLayout: key == "reply",
                to: directory.appendingPathComponent("mac-notch-popover-\(key)-dark.png"))
        }
        let step = TourDirector.Step(section: nil, title: "Tap me to start recording",
            body: "Today’s memories and to-dos show up in Chat and Actions.", cta: nil)
        for scheme in [ColorScheme.light, .dark] {
            let suffix = scheme == .light ? "light" : "dark"
            capture(ZStack {
                desktop(scheme)
                HStack(spacing: 10) {
                    FloatingHoverPill(isRecording: false, onRecord: {}, onChat: {})
                    ArcaPet(size: 76, mood: .idle, desktopCompanion: true)
                        .frame(width: 76, height: 76)
                }
            }, size: NSSize(width: 640, height: 130), scheme: scheme,
                to: directory.appendingPathComponent("mac-floating-pill-\(suffix).png"))
            capture(ZStack {
                desktop(scheme)
                HStack(alignment: .bottom, spacing: 10) {
                    ArcaPet(size: 68, mood: .excited, desktopCompanion: true)
                        .frame(width: 68, height: 68)
                    FloatingTourBubble(step: step, stepCount: 7, index: 1, isLast: false,
                        onSkip: {}, onRecord: {}, onNext: {})
                }
            }, size: NSSize(width: 640, height: 210), scheme: scheme,
                to: directory.appendingPathComponent("mac-floating-tour-\(suffix).png"))
            if let finalStep = CompanionTour.steps(companionName: "Juniper").last {
                capture(ZStack {
                    desktop(scheme)
                    HStack(alignment: .bottom, spacing: 10) {
                        ArcaPet(size: 68, mood: .excited, desktopCompanion: true)
                        FloatingTourBubble(step: finalStep, stepCount: 9, index: 8, isLast: true,
                            onSkip: {}, onRecord: {}, onNext: {})
                    }.padding(12)
                }, size: NSSize(width: 620, height: 210), scheme: scheme,
                    to: directory.appendingPathComponent("mac-floating-tour-final-\(suffix).png"))
            }
            capture(ZStack {
                desktop(scheme)
                VStack(alignment: .leading, spacing: 36) {
                    VStack(alignment: .leading, spacing: 14) {
                        Text("Floating ARCA. Hover shows Record and Chat; click opens the chat window.")
                            .arcaTypography(size: 13, lineHeight: 18, weight: .medium)
                        HStack {
                            Spacer()
                            FloatingHoverPill(isRecording: false, onRecord: {}, onChat: {})
                            ArcaPet(size: 76, mood: .idle, desktopCompanion: true)
                        }
                    }
                    VStack(alignment: .leading, spacing: 14) {
                        Text("First-run tour. The bubble is the assistant bubble on glass.")
                            .arcaTypography(size: 13, lineHeight: 18, weight: .medium)
                            .frame(height: 18)
                        HStack(alignment: .bottom, spacing: 10) {
                            ArcaPet(size: 68, mood: .excited, desktopCompanion: true)
                            FloatingTourBubble(step: step, stepCount: 7, index: 1, isLast: false,
                                onSkip: {}, onRecord: {}, onNext: {})
                        }
                    }
                    Spacer(minLength: 0)
                }.padding(.horizontal, 36).padding(.top, 32).padding(.bottom, 36)
                    .foregroundStyle(ArcaTheme.ink)
            }, size: NSSize(width: 640, height: 420), scheme: scheme,
                to: directory.appendingPathComponent("mac-floating-\(suffix).png"))
        }
        renderMarkdownReports(to: directory)
    }

    private static func renderMarkdownReports(to directory: URL) {
        let message = "## **Review**\n[Source](https://example.invalid) and **“확인”**입니다.\n> A quoted decision.\n- [x] Checked\n```text\n**literal** $5\n```"
        let briefing = [
            "**Review** the [source](https://example.invalid).",
            "- [x] Read the proposal\n- [ ] Ask for **approval**",
            "7. Keep this number\n8. Keep the next number\n> Nothing was sent."
        ]
        for scheme in [ColorScheme.light, .dark] {
            capture(ZStack {
                desktop(scheme)
                HStack(alignment: .top, spacing: 24) {
                    VStack(alignment: .leading, spacing: 12) {
                        NotchLogRow(text: "Plain reply.", isUser: true)
                        NotchLogRow(text: message, isUser: true)
                        NotchLogRow(text: message, isUser: false)
                        NotchLogRow(text: "Streaming **unfinished and `code", isUser: false)
                        NotchLogRow(text: "📎 Shared text: **raw_evidence** from file_name_v2.md",
                                    isUser: true, rendersMarkdown: false)
                        NotchLogRow(text: "Couldn't read this. HTTP 500: **bad_request** [x](https://example.invalid)",
                                    isUser: false, rendersMarkdown: false)
                    }.frame(width: 342)
                    VStack(alignment: .leading, spacing: 20) {
                        NotchBriefingSection(title: "Compact briefing", items: briefing, tint: ArcaTheme.o1)
                        NotchBriefingSection(title: "Full briefing", items: briefing, tint: ArcaTheme.o1, full: true)
                        NotchBriefingSection(title: "Code and literal math", items: ["```text\n**literal** $5\n```\n\\(x + y\\)"],
                                             tint: ArcaTheme.link, full: true)
                    }.frame(width: 400)
                }
                .padding(24).foregroundStyle(ArcaTheme.ink)
                .background(.black, in: RoundedRectangle(cornerRadius: 26))
                .environment(\.colorScheme, .dark)
            }, size: NSSize(width: 850, height: 900), scheme: scheme,
                to: directory.appendingPathComponent("mac-notch-markdown-reports-\(scheme == .light ? "light" : "dark").png"))
        }
    }

    static func assertDashboardPresentationLifetime() {
        let agent = NotchAgent()
        let state = NotchPresentationProbeState()
        let startedAt = ProcessInfo.processInfo.systemUptime
        agent.isPointerInDashboard = { state.pointerInside }
        let panel = NSPanel(contentRect: NSRect(x: -10_000, y: -10_000, width: 240, height: 80),
                            styleMask: [.borderless], backing: .buffered, defer: false)
        panel.isReleasedWhenClosed = false
        panel.level = .statusBar
        panel.appearance = NSAppearance(named: .darkAqua)
        let host = NSHostingView(rootView: NotchPresentationProbe(state: state)
            .environment(\.dashboardPresentation, { id, presented in
                agent.dashboardPresentationChanged(id: id, presented: presented)
                if presented { state.deliveredHolds.insert(id) }
                else { state.deliveredHolds.remove(id) }
                assertionLog("flag=\(presented) elapsed=\(elapsed(since: startedAt)) mode=\(agent.mode)")
            }))
        panel.contentView = host
        panel.orderBack(nil)
        host.layoutSubtreeIfNeeded()

        agent.hoverOpen()
        state.presented = true
        waitForAssertion("first presentation delivered", agent: agent) { !state.deliveredHolds.isEmpty }
        agent.hoverClose()
        assertStill(.dashboard, "presented popup holds outside", agent: agent)
        let outsideDismissal = ProcessInfo.processInfo.systemUptime
        state.presented = false
        waitForAssertion("outside dismissal delivered", agent: agent, since: outsideDismissal) { state.deliveredHolds.isEmpty }
        waitForAssertion("outside dismissal closes", agent: agent, since: outsideDismissal) { agent.mode == .idle }

        agent.hoverOpen()
        state.pointerInside = true
        state.presented = true
        waitForAssertion("inside presentation delivered", agent: agent) { !state.deliveredHolds.isEmpty }
        agent.hoverClose()
        state.presented = false
        waitForAssertion("inside dismissal delivered", agent: agent) { state.deliveredHolds.isEmpty }
        assertStill(.dashboard, "dismissal queries inside pointer", agent: agent)
        state.pointerInside = false
        agent.hoverClose()
        waitForAssertion("no-popup hover closes", agent: agent) { agent.mode == .idle }

        agent.hoverOpen()
        state.presented = true
        waitForAssertion("removal presentation delivered", agent: agent) { !state.deliveredHolds.isEmpty }
        agent.hoverClose()
        let anchorRemoval = ProcessInfo.processInfo.systemUptime
        state.anchorVisible = false
        waitForAssertion("anchor removal delivered", agent: agent, since: anchorRemoval) { state.deliveredHolds.isEmpty }
        waitForAssertion("anchor removal closes", agent: agent, since: anchorRemoval) { agent.mode == .idle }

        state.presented = false
        state.anchorVisible = true
        agent.hoverOpen()
        state.presented = true
        waitForAssertion("chat presentation delivered", agent: agent) { !state.deliveredHolds.isEmpty }
        agent.startBlankChat()
        waitForAssertion("chat mode entered", agent: agent) { agent.mode == .chat }
        state.presented = false
        waitForAssertion("late chat dismissal delivered", agent: agent) { state.deliveredHolds.isEmpty }
        assertStill(.chat, "late dismissal preserves chat", agent: agent)
        panel.contentView = nil
        panel.close()
        assertionLog("presentation-flag assertions passed")
    }

    private static func waitForAssertion(_ name: String, agent: NotchAgent,
                                         since beganAt: TimeInterval? = nil, condition: () -> Bool) {
        let start = beganAt ?? ProcessInfo.processInfo.systemUptime
        while !condition(), ProcessInfo.processInfo.systemUptime - start < 5 {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        let result = "\(name) elapsed=\(elapsed(since: start)) mode=\(agent.mode)"
        assertionLog(result)
        precondition(condition(), "\(result); condition did not hold within 5s")
    }

    private static func assertStill(_ mode: NotchAgent.Mode, _ name: String, agent: NotchAgent) {
        let start = ProcessInfo.processInfo.systemUptime
        while ProcessInfo.processInfo.systemUptime - start < 1 {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        let result = "\(name) elapsed=\(elapsed(since: start)) mode=\(agent.mode)"
        assertionLog(result)
        precondition(agent.mode == mode, "\(result); expected \(mode) after the grace interval")
    }

    private static func elapsed(since start: TimeInterval) -> String {
        String(format: "%.3fs", ProcessInfo.processInfo.systemUptime - start)
    }

    private static func assertionLog(_ message: String) {
        FileHandle.standardOutput.write(Data("notch-assert \(message)\n".utf8))
    }

    static func desktop(_ scheme: ColorScheme) -> some View {
        LinearGradient(colors: scheme == .light
            ? [Color(hex: 0xDCE3EE), Color(hex: 0xF3E7DC)]
            : [Color(hex: 0x1B2030), Color(hex: 0x2A1E1A)], startPoint: .top, endPoint: .bottom)
    }

    static func capture<V: View>(_ view: V, size: NSSize, scheme: ColorScheme = .dark,
                                 settleNativeLayout: Bool = false, to url: URL) {
        MacWindowPreviews.capture(view, size: size, scheme: scheme, settleNativeLayout: settleNativeLayout, to: url)
    }
}
@MainActor
@Observable
private final class NotchPresentationProbeState {
    var presented = false
    var anchorVisible = true
    var pointerInside = false
    var deliveredHolds: Set<UUID> = []
}

private struct NotchPresentationProbe: View {
    @Bindable var state: NotchPresentationProbeState

    var body: some View {
        VStack {
            if state.anchorVisible {
                Button("Fictional popup") { state.presented = true }
                    .notchDashboardPresentation(isPresented: state.presented)
                    .popover(isPresented: $state.presented) {
                        Text("Fictional detail").padding(16)
                    }
            }
        }.frame(width: 240, height: 80)
    }
}

#endif
