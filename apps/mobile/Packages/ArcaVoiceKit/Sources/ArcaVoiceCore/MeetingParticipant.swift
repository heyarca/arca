import Foundation

/// Someone expected in a meeting, known before a word is recorded.
///
/// Lives in `ArcaVoiceCore` rather than `Intelligence` because the stored model
/// in `Store` has to hold these, and `Store` depends on core alone.
///
/// Knowing the names up front pays off even with no speaker separation at all:
/// they go to the recognizer as expected vocabulary, so Korean names stop coming
/// back as homophones; they stay on the record as who was expected; and they
/// can be offered as recipients for meeting notes.
public struct MeetingParticipant: Sendable, Codable, Equatable, Hashable, Identifiable {
    /// Where the name came from, so the UI can show what it inferred versus
    /// what the user typed — and so a wrong guess is obvious rather than
    /// looking like something the user asserted.
    public enum Origin: String, Sendable, Codable {
        case typed
        case calendar
        /// Read off a meeting app's participant tiles (macOS).
        case screen
        /// A name extracted from the transcript, not a verified recipient.
        case transcript
        case legacy

        public init(from decoder: Decoder) throws {
            let raw = try decoder.singleValueContainer().decode(String.self)
            self = Self(rawValue: raw) ?? .legacy
        }
    }

    public var name: String
    public var email: String?
    public var origin: Origin
    /// Address provenance can differ from the name when a calendar invite
    /// supplies an email for a name the user typed. Optional for older records.
    public var emailOrigin: Origin?
    public var confirmed: Bool?
    public var rosterId: UUID?
    /// A paired device supplied this row, not this device's email editor.
    public var relayed: Bool?

    #if os(macOS)
    public var isCalendarAddress: Bool {
        email != nil && (emailOrigin ?? origin) == .calendar
    }

    public var isInitiallySelectedForEmail: Bool {
        email?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false
            && (emailOrigin ?? origin) == .typed && relayed != true
    }
    #endif

    /// Editing one field does not confirm the other field's calendar value.
    public func editing(name: String, email: String?) -> Self {
        var updated = Self(name: name, email: email)
        if updated.name.caseInsensitiveCompare(self.name) == .orderedSame {
            updated.origin = origin
        }
        if let email = updated.email, self.email?.caseInsensitiveCompare(email) == .orderedSame {
            updated.emailOrigin = emailOrigin ?? origin
        }
        updated.rosterId = rosterId
        updated.confirmed = true
        updated.relayed = relayed
        return updated
    }

    /// The relay ID survives edits. Legacy rows identify by email or name.
    public var id: String {
        if let rosterId { return rosterId.uuidString }
        if let email, !email.isEmpty { return email.lowercased() }
        return name.lowercased()
    }

    public init(name: String, email: String? = nil, origin: Origin = .typed) {
        self.name = name.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedEmail = email?.trimmingCharacters(in: .whitespacesAndNewlines)
        self.email = (trimmedEmail?.isEmpty == false) ? trimmedEmail : nil
        self.origin = origin
        self.emailOrigin = self.email == nil ? nil : origin
    }
}

extension Array where Element == MeetingParticipant {
    /// Adds without duplicating, preferring the entry that carries more.
    ///
    /// A typed name and a calendar invite for the same person should end as one
    /// participant holding both the name the user recognizes and the address the
    /// minutes can go to.
    public func merging(_ incoming: [MeetingParticipant]) -> [MeetingParticipant] {
        var result = self
        for candidate in incoming where !candidate.name.isEmpty {
            // Not `id` equality: the common case is a name typed with no address and
            // then the same person pulled from an invite *with* one, and those
            // two have different ids by construction. Two addresses that differ
            // really are two people, even under one name; otherwise fall back to
            // the name.
            let index = result.firstIndex { existing in
                if let existingEmail = existing.email?.lowercased(),
                   let candidateEmail = candidate.email?.lowercased() {
                    return existingEmail == candidateEmail
                }
                return existing.name.caseInsensitiveCompare(candidate.name) == .orderedSame
            }
            guard let index else {
                result.append(candidate)
                continue
            }
            if result[index].email == nil, let email = candidate.email {
                result[index].email = email
                result[index].emailOrigin = candidate.emailOrigin ?? candidate.origin
            }
            // A hand-typed name is the one the user will recognize; never let a
            // calendar's "MIN SUNG PARK" overwrite it.
            if result[index].origin != .typed, candidate.origin == .typed {
                if result[index].email != nil, result[index].emailOrigin == nil {
                    result[index].emailOrigin = result[index].origin
                }
                result[index].name = candidate.name
                result[index].origin = .typed
            }
        }
        return result
    }

    #if os(macOS)
    public func removingCalendarFields(for ids: Set<String>) -> [MeetingParticipant] {
        compactMap { entry in
            guard ids.contains(entry.id) else { return entry }
            var updated = entry
            if updated.origin == .calendar {
                guard let email = updated.email, !updated.isCalendarAddress else { return nil }
                return MeetingParticipant(name: email, email: email, origin: updated.emailOrigin ?? .typed)
            }
            if updated.isCalendarAddress {
                updated.email = nil
                updated.emailOrigin = nil
            }
            return updated
        }
    }
    #endif

    /// Invitations are useful vocabulary, but do not establish attendance.
    public func speakerCandidates(excluding ownerName: String) -> [String] {
        filter { $0.origin != .calendar }.vocabulary(excluding: ownerName)
    }

    /// Names for the recognizer, owner excluded — the owner's own name is not
    /// something they say aloud.
    public func vocabulary(excluding ownerName: String) -> [String] {
        compactMap { participant in
            let name = participant.name
            guard !name.isEmpty,
                  name.caseInsensitiveCompare(ownerName) != .orderedSame else { return nil }
            return name
        }
    }
}

#if os(macOS)
/// Display rows for the Participants card, not inputs to recipient selection.
public struct MacSessionParticipant: Identifiable, Hashable {
    public var id: String { plannedParticipantID.map { "planned:\($0)" } ?? "speaker:\(name)" }
    public var name: String
    public var email: String?
    public var isSegmentSpeaker: Bool
    public var origin: MeetingParticipant.Origin?
    public var emailOrigin: MeetingParticipant.Origin?
    public var plannedParticipantID: String?

    public var hasCalendarFields: Bool { origin == .calendar || emailOrigin == .calendar }

    /// A remembered address can appear on a planned row without becoming a stored field.
    public var emailForEditing: String? {
        plannedParticipantID != nil && emailOrigin == nil ? nil : email
    }

    public init(name: String, email: String?, isSegmentSpeaker: Bool, origin: MeetingParticipant.Origin? = nil,
                emailOrigin: MeetingParticipant.Origin? = nil, plannedParticipantID: String? = nil) {
        self.name = name
        self.email = email
        self.isSegmentSpeaker = isSegmentSpeaker
        self.origin = origin
        self.emailOrigin = emailOrigin
        self.plannedParticipantID = plannedParticipantID
    }

    public static func rows(speakerNames: [String], planned: [MeetingParticipant],
                            remembered: [(name: String, email: String?)]) -> [Self] {
        func nameKey(_ name: String) -> String { name.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
        var addressesByName: [String: [String: String]] = [:]
        for record in remembered {
            guard let email = record.email?.trimmingCharacters(in: .whitespacesAndNewlines), !email.isEmpty else { continue }
            addressesByName[nameKey(record.name), default: [:]][email.lowercased()] = email
        }
        let plannedByName = Dictionary(grouping: planned) { nameKey($0.name) }
        let speakersByName = Dictionary(grouping: speakerNames.indices) { nameKey(speakerNames[$0]) }
        var rows = speakerNames.map { name in
            let addresses = addressesByName[nameKey(name)]
            // SpeakerRecord has no stored address provenance. Do not relabel a remembered address as typed.
            return Self(name: name, email: addresses?.count == 1 ? addresses?.values.first : nil, isSegmentSpeaker: true)
        }
        for participant in planned {
            let key = nameKey(participant.name)
            let exact = participant.email.map { email in
                speakerNames.indices.filter {
                    rows[$0].plannedParticipantID == nil && rows[$0].email?.caseInsensitiveCompare(email) == .orderedSame
                }
            } ?? []
            var match = exact.count == 1 ? exact.first : nil
            if exact.isEmpty, plannedByName[key]?.count == 1, let speakers = speakersByName[key], speakers.count == 1,
               let index = speakers.first, rows[index].plannedParticipantID == nil,
               (addressesByName[key]?.count ?? 0) <= 1, participant.email == nil || rows[index].email == nil {
                match = index
            }
            let row = Self(name: participant.name, email: participant.email ?? match.flatMap { rows[$0].email },
                           isSegmentSpeaker: match != nil, origin: participant.origin,
                           emailOrigin: participant.email.map { _ in participant.emailOrigin ?? participant.origin },
                           plannedParticipantID: participant.id)
            if let match { rows[match] = row }
            else { rows.append(row) }
        }
        return rows
    }
}

/// Options for the Mac email sheet. A remembered speaker address is a name-based
/// suggestion, not confirmation that its owner is the person in this meeting.
public struct MeetingEmailRecipient: Identifiable {
    public var id: String { email.lowercased() }
    public let name: String
    public let email: String
    public let isCalendar: Bool
    public let isFallback: Bool
    public private(set) var isInitiallySelected: Bool

    public static func options(planned: [MeetingParticipant], remembered: [MeetingParticipant],
                               fallback: String, fallbackName: String) -> [Self] {
        enum Source { case remembered, planned, fallback }
        // A calendar address always requires consent. An explicitly entered planned address
        // can override a remembered suggestion; a default can only add a new option.
        enum Priority: Int { case fallback, recommendation, explicit, calendarVeto }
        var results: [(option: Self, priority: Priority)] = []
        var indices: [String: Int] = [:]
        func append(_ participant: MeetingParticipant, source: Source) {
            guard let email = participant.email?.trimmingCharacters(in: .whitespacesAndNewlines),
                  !email.isEmpty else { return }
            // A remembered speaker is matched by name only — never proof the
            // address belongs to someone in this meeting, so it is offered unchecked.
            let option = Self(name: participant.name, email: email, isCalendar: participant.isCalendarAddress,
                              isFallback: source == .fallback, isInitiallySelected: participant.isInitiallySelectedForEmail
                                  && source != .remembered)
            let priority: Priority
            if option.isCalendar { priority = .calendarVeto }
            else if source == .planned, (participant.emailOrigin ?? participant.origin) == .typed { priority = .explicit }
            else { priority = source == .fallback ? .fallback : .recommendation }
            if let index = indices[option.id] {
                if priority.rawValue > results[index].priority.rawValue {
                    results[index] = (option, priority)
                } else if priority == results[index].priority, !option.isInitiallySelected {
                    results[index].option.isInitiallySelected = false
                }
            } else {
                indices[option.id] = results.count
                results.append((option, priority))
            }
        }
        for participant in remembered { append(participant, source: .remembered) }
        for participant in planned { append(participant, source: .planned) }
        append(MeetingParticipant(name: fallbackName, email: fallback), source: .fallback)
        return results.map(\.option)
    }
}
#endif
