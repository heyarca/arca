import SwiftUI
import ArcaVoiceKit

#if os(macOS)
typealias SessionParticipant = MacSessionParticipant
#else
struct SessionParticipant: Identifiable, Hashable {
    var id: String { plannedParticipantID ?? email?.lowercased() ?? name.lowercased() }
    var name: String
    var email: String?
    var isSegmentSpeaker: Bool
    var plannedParticipantID: String? = nil
}
#endif

struct SpeakerEditRequest: Identifiable, Equatable {
    enum Mode: Equatable {
        case existing(oldName: String)
        case suggestion(attendee: CalendarAttendeeInfo)
        case planned(id: String)
    }

    let id = UUID()
    var mode: Mode
    var name: String
    var email: String
    var selectedSpeakerName: String?
}

struct ParticipantsCard: View {
    let participants: [SessionParticipant]
    let speakerNames: [String]
    let sessionStart: Date
    let sessionEnd: Date
    let onSaveSpeaker: (String, String, String?) -> Void
    #if os(macOS)
    var meetingApp: String? = nil
    var onSaveCalendarSuggestion: (MeetingParticipant, String?) -> Void = { _, _ in }
    var onEditPlannedParticipant: (String, String, String?) -> Void = { _, _, _ in }
    var onRemoveCalendarParticipant: (Set<String>) -> Void = { _ in }
    #else
    let onAddParticipantOnly: (String, String) -> Void
    var onEditPlannedParticipant: (String, String, String?) -> Void = { _, _, _ in }
    var onRemovePlannedParticipant: (String) -> Void = { _ in }
    let isFetching: Bool
    let calendarError: String?
    let suggestedEvent: CalendarEventInfo?
    let onFetchCalendar: () -> Void
    let onConnectCalendar: (() -> Void)?
    #endif

    @State private var editRequest: SpeakerEditRequest?
    #if os(macOS)
    @State private var isFetching = false
    @State private var calendarError: String?
    @State private var suggestedEvent: CalendarEventInfo?
    #endif

    var body: some View {
        Group {
            #if os(macOS)
            ArcaInfoCard(maxWidth: .infinity) { cardContent }
            #else
            ArcaInfoCard { cardContent }
            #endif
        }
        .popover(item: $editRequest) { request in
            SpeakerAssignmentPopover(
                request: request,
                speakerNames: speakerNames,
                onCancel: { editRequest = nil },
                onSave: save
            )
            .frame(minWidth: 320)
            .padding()
        }
    }

    @ViewBuilder
    private var cardContent: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 12) {
            Label(L("참가자", "Participants"), systemImage: "person.2.fill")
                .arcaTypography(size: 16, lineHeight: 20, weight: .semibold, tracking: -0.16)
                .foregroundStyle(ArcaTheme.ink)
            calendarButton
        }
        #else
        VStack(alignment: .leading, spacing: 8) {
            Label(L("참가자", "Participants"), systemImage: "person.2.fill")
                .arcaText(.headline)
            calendarButton
                .arcaText(.caption)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        #endif

        if participants.isEmpty {
            Text(L("캘린더에서 불러오면 여기에 참가자가 보여요", "Pull from your calendar to see participants here"))
                #if os(macOS)
                .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                .foregroundStyle(ArcaTheme.dim)
                .fixedSize(horizontal: false, vertical: true)
                #else
                .arcaText(.body)
                .foregroundStyle(.secondary)
                #endif
        } else {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(participants) { participant in
                        Button {
                            var mode = SpeakerEditRequest.Mode.existing(oldName: participant.name)
                            if let id = participant.plannedParticipantID { mode = .planned(id: id) }
                            #if os(macOS)
                            let email = participant.emailForEditing
                            #else
                            let email = participant.email
                            #endif
                            editRequest = SpeakerEditRequest(
                                mode: mode,
                                name: participant.name,
                                email: email ?? "",
                                selectedSpeakerName: participant.name
                            )
                        } label: {
                            participantChip(participant)
                        }
                        .buttonStyle(.arcaPress)
                        #if os(macOS)
                        .contentShape(Capsule())
                        .arcaInteractiveCursor()
                        #endif
                        #if os(macOS)
                        if participant.hasCalendarFields, let id = participant.plannedParticipantID {
                            Button {
                                onRemoveCalendarParticipant([id])
                            } label: {
                                Image(systemName: "xmark")
                                    .arcaTypography(size: 12, lineHeight: 16, weight: .semibold)
                                    .foregroundStyle(ArcaTheme.dim)
                                    .frame(width: 28, height: 28)
                                    .contentShape(Circle())
                            }
                            .buttonStyle(.plain)
                            .arcaInteractiveCursor()
                            .help(L("캘린더 참가자 빼기", "Remove calendar participant"))
                            .accessibilityLabel(L("캘린더 참가자 \(participant.name) 빼기", "Remove calendar participant \(participant.name)"))
                        }
                        #else
                        if let id = participant.plannedParticipantID {
                            Button {
                                onRemovePlannedParticipant(id)
                            } label: {
                                Image(systemName: "xmark.circle")
                                    .foregroundStyle(.secondary)
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(L("참가자 \(participant.name) 빼기", "Remove participant \(participant.name)"))
                        }
                        #endif
                    }
                }
            }
        }

        if let suggestedEvent {
            VStack(alignment: .leading, spacing: 8) {
                Text(suggestedEvent.title)
                    #if os(macOS)
                    .arcaTypography(size: 13, lineHeight: 18, weight: .semibold)
                    .foregroundStyle(ArcaTheme.dim)
                    .fixedSize(horizontal: false, vertical: true)
                    #else
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                    #endif
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(suggestedEvent.attendees, id: \.self) { attendee in
                            Button {
                                let initialSpeaker: String? = nil
                                editRequest = SpeakerEditRequest(
                                    mode: .suggestion(attendee: attendee),
                                    name: attendee.displayName ?? attendee.email,
                                    email: attendee.email,
                                    selectedSpeakerName: initialSpeaker
                                )
                            } label: {
                                suggestionChip(attendee)
                            }
                            .buttonStyle(.arcaPress)
                        }
                    }
                }
            }
        }

        if let calendarError {
            Text(calendarError)
                #if os(macOS)
                .arcaTypography(size: 13, lineHeight: 18)
                .foregroundStyle(ArcaTheme.o1)
                .fixedSize(horizontal: false, vertical: true)
                #else
                .font(.caption)
                .foregroundStyle(.orange)
                #endif
        }
        #if os(iOS)
        if let onConnectCalendar {
            Button(L("Google Calendar 연결하기", "Connect Google Calendar"), action: onConnectCalendar)
                .arcaText(.caption)
                .foregroundStyle(ArcaTheme.link)
        }
        #endif
    }

    private var calendarButton: some View {
        Button {
            #if os(macOS)
            fetchCalendarAttendees()
            #else
            onFetchCalendar()
            #endif
        } label: {
            #if os(macOS)
            ArcaInsetPill {
                if isFetching {
                    ProgressView().controlSize(.small)
                        .accessibilityLabel(L("캘린더에서 참석자 불러오기", "Pull attendees from your calendar"))
                } else {
                    Label(L("캘린더에서 참석자 불러오기", "Pull attendees from your calendar"),
                          systemImage: "calendar.badge.person.crop")
                        .multilineTextAlignment(.center)
                        .fixedSize(horizontal: false, vertical: true)
                        .padding(.horizontal, 16).padding(.vertical, 10)
                }
            }
            #else
            if isFetching {
                ProgressView().controlSize(.small)
            } else {
                Label(L("캘린더에서 참석자 불러오기", "Pull attendees from your calendar"),
                      systemImage: "calendar.badge.person.crop")
            }
            #endif
        }
        #if os(macOS)
        .buttonStyle(.plain)
        .contentShape(Capsule())
        .arcaInteractiveCursor()
        #endif
        .disabled(isFetching)
    }

    private func participantChip(_ participant: SessionParticipant) -> some View {
        #if os(macOS)
        ArcaInsetPill {
            HStack(spacing: 7) {
                Circle()
                    .fill(SessionSpeakerStyle.color(for: participant.name))
                    .frame(width: 8, height: 8)
                VStack(alignment: .leading, spacing: 2) {
                    Text(participant.name)
                        .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    if participant.hasCalendarFields {
                        Label(L("캘린더에서 불러옴", "From calendar"), systemImage: "calendar")
                            .arcaTypography(size: 11, lineHeight: 14)
                            .foregroundStyle(ArcaTheme.dim)
                    }
                }
                if participant.email != nil {
                    Image(systemName: "envelope.fill")
                        .font(.system(size: 12))
                        .foregroundStyle(ArcaTheme.dim)
                }
            }
            .padding(.horizontal, 16)
        }
        .fixedSize(horizontal: true, vertical: false)
        #else
        HStack(spacing: 7) {
            Circle()
                .fill(SessionSpeakerStyle.color(for: participant.name))
                .frame(width: 8, height: 8)
            Text(participant.name)
                .font(.caption.weight(.semibold))
            if participant.email != nil {
                Image(systemName: "envelope.fill")
                    .font(.caption2)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(.background.opacity(0.75), in: Capsule())
        .overlay(Capsule().stroke(.quaternary, lineWidth: 1))
        #endif
    }

    private func suggestionChip(_ attendee: CalendarAttendeeInfo) -> some View {
        #if os(macOS)
        ArcaInsetPill {
            HStack(spacing: 7) {
                Image(systemName: "plus.circle.fill")
                    .foregroundStyle(ArcaTheme.live)
                VStack(alignment: .leading, spacing: 2) {
                    Text(attendee.displayName ?? attendee.email)
                        .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                    Text(attendee.email)
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.dim)
                }
            }
            .padding(.horizontal, 16).padding(.vertical, 8)
        }
        .fixedSize(horizontal: true, vertical: false)
        #else
        HStack(spacing: 7) {
            Image(systemName: "plus.circle.fill")
                .foregroundStyle(.green)
            VStack(alignment: .leading, spacing: 1) {
                Text(attendee.displayName ?? attendee.email)
                    .font(.caption.weight(.semibold))
                Text(attendee.email)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(.green.opacity(0.08), in: Capsule())
        #endif
    }

    #if DEBUG && os(macOS)
    static func preview(participants: [SessionParticipant], isFetching: Bool = false,
                        calendarError: String? = nil, suggestedEvent: CalendarEventInfo? = nil) -> Self {
        let date = Date(timeIntervalSince1970: 1_800_000_000)
        var card = Self(participants: participants, speakerNames: participants.map(\.name),
                        sessionStart: date, sessionEnd: date.addingTimeInterval(1800),
                        onSaveSpeaker: { _, _, _ in })
        card._isFetching = State(initialValue: isFetching)
        card._calendarError = State(initialValue: calendarError)
        card._suggestedEvent = State(initialValue: suggestedEvent)
        return card
    }
    #endif

    #if os(macOS)
    private func fetchCalendarAttendees() {
        calendarError = nil
        suggestedEvent = nil
        isFetching = true

        Task { @MainActor in
            defer { isFetching = false }
            guard let reader = ComposioCalendarReader.fromArcaConfig() else {
                calendarError = L("커넥터에서 Google Calendar를 연결하면 불러올 수 있어요.",
                                  "Connect Google Calendar in Connectors to pull attendees.")
                return
            }
            do {
                let events = try await reader.eventsOverlapping(start: sessionStart, end: sessionEnd)
                let selected = CalendarOverlapScorer.meetingForRecordedSession(
                    in: events, start: sessionStart, end: sessionEnd, meetingApp: meetingApp)
                guard let best = selected else {
                    calendarError = L("이 녹음과 겹치는 일정 하나를 확실히 고르지 못했어요.",
                                      "Couldn't identify a single calendar event for this recording.")
                    return
                }
                suggestedEvent = best
                if best.attendees.isEmpty {
                    calendarError = L("이 일정에는 참석자 이메일이 없어요.",
                                      "That event has no attendee emails.")
                }
            } catch {
                calendarError = error.localizedDescription
            }
        }
    }
    #endif

    private func save(_ request: SpeakerEditRequest) {
        let name = request.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let email = request.email.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }

        switch request.mode {
        case .existing(let oldName):
            onSaveSpeaker(oldName, name, email.isEmpty ? nil : email)
        case .planned(let id):
            onEditPlannedParticipant(id, name, email.isEmpty ? nil : email)
        #if os(macOS)
        case .suggestion(let attendee):
            let original = MeetingParticipant(name: attendee.displayName ?? attendee.email,
                                              email: attendee.email, origin: .calendar)
            onSaveCalendarSuggestion(original.editing(name: name, email: email), request.selectedSpeakerName)
        #else
        case .suggestion:
            if let selected = request.selectedSpeakerName, !selected.isEmpty {
                onSaveSpeaker(selected, name, email.isEmpty ? nil : email)
            } else if !email.isEmpty {
                onAddParticipantOnly(name, email)
            }
        #endif
        }
        editRequest = nil
    }
}

struct SpeakerAssignmentPopover: View {
    @State var request: SpeakerEditRequest
    let speakerNames: [String]
    let onCancel: () -> Void
    let onSave: (SpeakerEditRequest) -> Void

    #if os(macOS)
    private var title: String {
        if case .planned = request.mode { return L("참가자 편집", "Edit participant") }
        return L("화자 정하기", "Assign speaker")
    }
    #endif

    var body: some View {
        #if os(macOS)
        VStack(alignment: .leading, spacing: 16) {
            Text(title)
                .arcaTypography(size: 17, lineHeight: 22, weight: .medium, tracking: -0.17)

            if case .suggestion = request.mode {
                VStack(alignment: .leading, spacing: 6) {
                    Text(L("연결할 화자", "Link to speaker"))
                        .arcaTypography(size: 13, lineHeight: 18)
                        .foregroundStyle(ArcaTheme.dim)
                    Menu {
                        Picker(L("연결할 화자", "Link to speaker"), selection: Binding(
                            get: { request.selectedSpeakerName ?? "" },
                            set: { request.selectedSpeakerName = $0.isEmpty ? nil : $0 }
                        )) {
                            Text(L("참가자로만 추가하기", "Add as participant only")).tag("")
                            ForEach(speakerNames, id: \.self) { name in
                                Text(name).tag(name)
                            }
                        }
                    } label: {
                        ArcaInsetPill {
                            HStack(spacing: 8) {
                                Text(request.selectedSpeakerName ?? L("참가자로만 추가하기", "Add as participant only"))
                                    .lineLimit(2)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                Image(systemName: "chevron.down")
                                    .font(.system(size: 12, weight: .semibold))
                                    .foregroundStyle(ArcaTheme.dim)
                            }
                            .padding(.horizontal, 16).padding(.vertical, 10)
                        }
                    }
                    .menuStyle(.button).buttonStyle(.plain).menuIndicator(.hidden)
                    .arcaInteractiveCursor()
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityLabel(L("연결할 화자", "Link to speaker"))
                    .accessibilityValue(request.selectedSpeakerName ?? L("참가자로만 추가하기", "Add as participant only"))
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                Text(L("이름", "Name"))
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
                TextField(L("이름", "Name"), text: $request.name)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .padding(12)
                    .background(ArcaTheme.control, in: RoundedRectangle(cornerRadius: 14))
                    .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(ArcaTheme.line2, lineWidth: 1))
            }
            VStack(alignment: .leading, spacing: 6) {
                Text(L("이메일", "Email"))
                    .arcaTypography(size: 13, lineHeight: 18)
                    .foregroundStyle(ArcaTheme.dim)
                TextField(L("이메일", "Email"), text: $request.email)
                    .textFieldStyle(.plain)
                    .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15)
                    .padding(12)
                    .background(ArcaTheme.control, in: RoundedRectangle(cornerRadius: 14))
                    .overlay(RoundedRectangle(cornerRadius: 14).strokeBorder(ArcaTheme.line2, lineWidth: 1))
            }
            HStack(spacing: 10) {
                Button(action: onCancel) {
                    ArcaInsetPill { Text(L("취소", "Cancel")) }
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                Button { onSave(request) } label: {
                    Text(L("저장하기", "Save"))
                        .arcaTypography(size: 15, lineHeight: 20, weight: .semibold, tracking: -0.15)
                        .foregroundStyle(ArcaTheme.primaryGlyph)
                        .frame(maxWidth: .infinity, minHeight: 50)
                        .background(ArcaTheme.primaryButton, in: Capsule())
                        .opacity(request.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? 0.4 : 1)
                }
                .buttonStyle(.plain)
                .arcaInteractiveCursor()
                .keyboardShortcut(.defaultAction)
                .disabled(request.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
        #else
        VStack(alignment: .leading, spacing: 12) {
            Text(L("화자 정하기", "Assign speaker"))
                .font(.headline)

            if case .suggestion = request.mode {
                Picker(L("연결할 화자", "Link to speaker"), selection: Binding(
                    get: { request.selectedSpeakerName ?? "" },
                    set: { request.selectedSpeakerName = $0.isEmpty ? nil : $0 }
                )) {
                    Text(L("참가자로만 추가하기", "Add as participant only")).tag("")
                    ForEach(speakerNames, id: \.self) { name in
                        Text(name).tag(name)
                    }
                }
            }

            TextField(L("이름", "Name"), text: $request.name)
                .textFieldStyle(.roundedBorder)
            TextField(L("이메일", "Email"), text: $request.email)
                .textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button(L("취소", "Cancel"), action: onCancel)
                Button(L("저장하기", "Save")) { onSave(request) }
                    .keyboardShortcut(.defaultAction)
                    .disabled(request.name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        #endif
    }
}
