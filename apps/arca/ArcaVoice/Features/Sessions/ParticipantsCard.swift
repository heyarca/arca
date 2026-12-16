import SwiftUI
import ArcaVoiceKit

struct SessionParticipant: Identifiable, Hashable {
    var id: String { plannedParticipantID ?? email?.lowercased() ?? name.lowercased() }
    var name: String
    var email: String?
    var isSegmentSpeaker: Bool
    var plannedParticipantID: String? = nil
}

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
    let onAddParticipantOnly: (String, String) -> Void
    var onEditPlannedParticipant: (String, String, String?) -> Void = { _, _, _ in }
    var onRemovePlannedParticipant: (String) -> Void = { _ in }
    let isFetching: Bool
    let calendarError: String?
    let suggestedEvent: CalendarEventInfo?
    let onFetchCalendar: () -> Void
    let onConnectCalendar: (() -> Void)?

    @State private var editRequest: SpeakerEditRequest?

    var body: some View {
        Group {
            ArcaInfoCard { cardContent }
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
        VStack(alignment: .leading, spacing: 8) {
            Label(L("참가자", "Participants"), systemImage: "person.2.fill")
                .arcaText(.headline)
            calendarButton
                .arcaText(.caption)
                .frame(maxWidth: .infinity, alignment: .leading)
        }

        if participants.isEmpty {
            Text(L("캘린더에서 불러오면 여기에 참가자가 보여요", "Pull from your calendar to see participants here"))
                .arcaText(.body)
                .foregroundStyle(.secondary)
        } else {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) {
                    ForEach(participants) { participant in
                        Button {
                            var mode = SpeakerEditRequest.Mode.existing(oldName: participant.name)
                            if let id = participant.plannedParticipantID { mode = .planned(id: id) }
                            let email = participant.email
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
                .font(.caption)
                .foregroundStyle(.orange)
        }
        if let onConnectCalendar {
            Button(L("Google Calendar 연결하기", "Connect Google Calendar"), action: onConnectCalendar)
                .arcaText(.caption)
                .foregroundStyle(ArcaTheme.link)
        }
    }

    private var calendarButton: some View {
        Button {
            onFetchCalendar()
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



    private func save(_ request: SpeakerEditRequest) {
        let name = request.name.trimmingCharacters(in: .whitespacesAndNewlines)
        let email = request.email.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }

        switch request.mode {
        case .existing(let oldName):
            onSaveSpeaker(oldName, name, email.isEmpty ? nil : email)
        case .planned(let id):
            onEditPlannedParticipant(id, name, email.isEmpty ? nil : email)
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
