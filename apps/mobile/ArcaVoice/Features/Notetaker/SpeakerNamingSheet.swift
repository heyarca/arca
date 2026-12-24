import SwiftUI
import SwiftData
import ArcaVoiceKit

/// Saves a speaker's name for a recording and remembers it for the next one.
/// The detailed page and the notetaker page both end here.
@MainActor
enum SpeakerNaming {
    /// `shown` is what the page showed of this voice when it asked; a better
    /// transcript may have replaced the lines since. `onlyTheseLines` limits the
    /// change to its sample, otherwise the voice gets the name everywhere.
    /// `editsPerson` is for a form that shows the person's address: what it
    /// holds, also an empty address, replaces what was known.
    static func save(_ session: RecordingSession, oldName: String, newName: String, email: String?,
                     shown: ShownVoice? = nil, onlyTheseLines: Bool = false, editsPerson: Bool = false,
                     records: [SpeakerRecord], context: ModelContext) {
        let name = newName.trimmingCharacters(in: .whitespacesAndNewlines)
        let email = email?.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !name.isEmpty else { return }
        let folder = SessionPaths.directory(for: session.directoryName)
        StoredSpeakers.keepNames(on: session, ownerName: AppServices.shared.ownerName, keptIn: folder)
        StoredSpeakers.rename(oldName, to: name, in: session, shown: shown, onlySample: onlyTheseLines, keptIn: folder)

        let record = SpeakerRecord.known(as: name, before: oldName, editsPerson: editsPerson, in: records)
            ?? SpeakerRecord(name: name, colorHex: SessionSpeakerStyle.hexColor(for: name))
        record.name = name
        if record.colorHex.isEmpty { record.colorHex = SessionSpeakerStyle.hexColor(for: name) }
        if let email, !email.isEmpty { record.email = email } else if editsPerson { record.email = nil }
        if record.modelContext == nil { context.insert(record) }

        session.touch()
        try? context.save()
        link(session, name: name, email: record.email)
    }

    /// docs/ARCA-PEOPLE.md §6 step 4: a speaker named with an email becomes
    /// (or matches) a person in ARCA Brain, with this meeting as an encounter.
    /// Name-only speakers are not sent — with no identity the server could not
    /// tell this 김철수 from last week's, and each meeting would mint another
    /// row. Fire-and-forget: the local rename already happened.
    private static func link(_ session: RecordingSession, name: String, email: String?) {
        guard let email, !email.isEmpty, PeopleClient.isAvailable else { return }
        let ref = session.directoryName
        let at = session.createdAt
        Task.detached {
            _ = await PeopleClient.linkSpeaker(name: name, email: email, meetingRef: ref, meetingAt: at)
        }
    }
}

struct SpeakerNamingRequest: Identifiable {
    let id = UUID()
    let speaker: String
    /// What this voice said, as a reminder of who it is.
    let lines: [StoredSegment]
    /// True when the user tapped one turn, so only that turn can be changed too.
    let canPickLines: Bool
    let shown: ShownVoice
}

struct SpeakerSuggestion: Identifiable {
    let name: String
    let email: String?
    let reason: String
    var id: String { name.lowercased() }
}

/// "Who is this?" — one tap on a suggestion names the voice everywhere.
struct SpeakerNamingSheet: View {
    let request: SpeakerNamingRequest
    let suggestions: [SpeakerSuggestion]
    let colors: [String: Color]
    let listen: (() -> Void)?
    let onSave: (_ name: String, _ email: String?, _ onlyTheseLines: Bool) -> Void

    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var onlyTheseLines = false

    private var typedName: String { name.trimmingCharacters(in: .whitespacesAndNewlines) }

    private var shown: [SpeakerSuggestion] {
        typedName.isEmpty ? suggestions : suggestions.filter { $0.name.localizedCaseInsensitiveContains(typedName) }
    }

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 18) {
                Text(SpeakerLabel.needsName(request.speaker)
                     ? L("\(request.speaker), 누구예요?", "Who is \(request.speaker)?")
                     : L("\(request.speaker) 이름 바꾸기", "Rename \(request.speaker)"))
                    .arcaText(.title2)
                sample
                if request.canPickLines {
                    ArcaSegmented(selection: $onlyTheseLines, options: [
                        (false, L("이 목소리 전부", "This voice everywhere")), (true, L("이 말만", "Only this turn")),
                    ])
                }
                HStack(spacing: 10) {
                    TextField(L("이름", "Name"), text: $name)
                        .arcaText(.body).autocorrectionDisabled().submitLabel(.done)
                        .onSubmit(saveTyped)
                        .padding(.horizontal, 16).frame(minHeight: 48)
                        .background(ArcaTheme.surface, in: Capsule())
                        .accessibilityIdentifier("speaker-name")
                    Button(action: saveTyped) {
                        Text(L("저장", "Save")).arcaText(.headline).foregroundStyle(ArcaTheme.primaryGlyph)
                            .padding(.horizontal, 20).frame(minHeight: 48)
                            .background(ArcaTheme.primaryButton, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .disabled(typedName.isEmpty).opacity(typedName.isEmpty ? 0.35 : 1)
                }
                if !shown.isEmpty {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(shown) { suggestion in
                            Button { save(suggestion.name, suggestion.email) } label: { row(suggestion) }
                                .buttonStyle(.plain)
                                .accessibilityIdentifier("speaker-suggestion")
                        }
                    }
                }
            }
            .padding(.horizontal, 20).padding(.top, 26).padding(.bottom, 24)
        }
        .foregroundStyle(ArcaTheme.ink)
        .background(ArcaTheme.bg)
        .presentationDetents([.medium, .large])
        .presentationDragIndicator(.visible)
    }

    @ViewBuilder private var sample: some View {
        let text = request.lines.map(\.text).joined(separator: " ")
        if !text.isEmpty {
            HStack(alignment: .top, spacing: 12) {
                if let listen {
                    ArcaPrimaryRoundButton(symbol: "play.fill", label: L("이 목소리 듣기", "Hear this voice"), action: listen)
                }
                Text(L("“\(text)”", "“\(text)”")).arcaTypography(size: 15, lineHeight: 22)
                    .foregroundStyle(ArcaTheme.dim).lineLimit(4)
            }
        }
    }

    private func row(_ suggestion: SpeakerSuggestion) -> some View {
        HStack(spacing: 12) {
            Circle().fill(colors[suggestion.name] ?? ArcaTheme.mute).frame(width: 10, height: 10)
            VStack(alignment: .leading, spacing: 1) {
                Text(suggestion.name).arcaText(.body)
                Text([suggestion.reason, suggestion.email].compactMap { $0 }.joined(separator: " · "))
                    .arcaText(.caption).foregroundStyle(ArcaTheme.mute).lineLimit(1)
            }
            Spacer(minLength: 0)
        }
        .frame(minHeight: 54).contentShape(Rectangle())
    }

    /// A typed name that is already known keeps that person's address.
    private func saveTyped() {
        guard !typedName.isEmpty else { return }
        save(typedName, suggestions.first { $0.name.caseInsensitiveCompare(typedName) == .orderedSame }?.email)
    }

    private func save(_ name: String, _ email: String?) {
        onSave(name, email, onlyTheseLines)
        dismiss()
    }
}
