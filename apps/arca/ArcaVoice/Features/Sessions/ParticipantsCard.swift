import SwiftUI
import ArcaVoiceKit

struct SessionParticipant: Identifiable, Hashable {
    var id: String { email?.lowercased() ?? name.lowercased() }
    var name: String
    var email: String?
    var isSegmentSpeaker: Bool
}

struct SpeakerEditRequest: Identifiable, Equatable {
    enum Mode: Equatable {
        case existing(oldName: String)
        case suggestion(attendee: CalendarAttendeeInfo)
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
    let onAddParticipantOnly: (String, String) -> Void

    @State private var editRequest: SpeakerEditRequest?
    @State private var isFetching = false
    @State private var calendarError: String?
    @State private var suggestedEvent: CalendarEventInfo?

    var body: some View {
        Group {
            #if os(macOS)
            VStack(alignment: .leading, spacing: 12) { cardContent }
                .padding(14)
                .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 12))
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
        HStack(spacing: 10) {
            Label(L("참가자", "Participants"), systemImage: "person.2.fill")
                .font(.headline)
            Spacer()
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
                .font(.callout)
                #else
                .arcaText(.body)
                #endif
                .foregroundStyle(.secondary)
        } else {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(participants) { participant in
                        Button {
                            editRequest = SpeakerEditRequest(
                                mode: .existing(oldName: participant.name),
                                name: participant.name,
                                email: participant.email ?? "",
                                selectedSpeakerName: participant.name
                            )
                        } label: {
                            participantChip(participant)
                        }
                        .buttonStyle(.arcaPress)
                    }
                }
            }
        }

        if let suggestedEvent {
            VStack(alignment: .leading, spacing: 8) {
                Text(suggestedEvent.title)
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.secondary)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(suggestedEvent.attendees, id: \.self) { attendee in
                            Button {
                                editRequest = SpeakerEditRequest(
                                    mode: .suggestion(attendee: attendee),
                                    name: attendee.displayName ?? attendee.email,
                                    email: attendee.email,
                                    selectedSpeakerName: speakerNames.first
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
                .font(.caption)
                .foregroundStyle(.orange)
        }
    }

    private var calendarButton: some View {
        Button {
            fetchCalendarAttendees()
        } label: {
            if isFetching {
                ProgressView().controlSize(.small)
            } else {
                Label(L("캘린더에서 참석자 불러오기", "Pull attendees from your calendar"),
                      systemImage: "calendar.badge.person.crop")
            }
        }
        .disabled(isFetching)
    }

    private func participantChip(_ participant: SessionParticipant) -> some View {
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
    }

    private func suggestionChip(_ attendee: CalendarAttendeeInfo) -> some View {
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
    }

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
                guard let best = CalendarOverlapScorer.bestEvent(overlapping: events, start: sessionStart, end: sessionEnd) else {
                    calendarError = L("이 녹음과 겹치는 일정을 찾지 못했어요.",
                                      "Couldn't find a calendar event overlapping this recording.")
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

    private func save(_ request: SpeakerEditRequest) {
        let name = request.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let email = request.email.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }

        switch request.mode {
        case .existing(let oldName):
            onSaveSpeaker(oldName, name, email.isEmpty ? nil : email)
        case .suggestion:
            if let selected = request.selectedSpeakerName, !selected.isEmpty {
                onSaveSpeaker(selected, name, email.isEmpty ? nil : email)
            } else if !email.isEmpty {
                onAddParticipantOnly(name, email)
            }
        }
        editRequest = nil
    }
}

struct SpeakerAssignmentPopover: View {
    @State var request: SpeakerEditRequest
    let speakerNames: [String]
    let onCancel: () -> Void
    let onSave: (SpeakerEditRequest) -> Void

    var body: some View {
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
    }
}
