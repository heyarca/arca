#if os(macOS)
import Foundation
import SwiftData
import ArcaVoiceCore

@MainActor
public final class LibraryCardCache {
    public struct Card {
        public let title: String
        public let lead: String?
        public let summary: String?
        public let topic: LibraryCard.Topic
        public var people: [LibraryCard.Person]
    }

    private struct Entry {
        let updatedAt: Date
        let speakers: [String]
        let participants: [MeetingParticipant]
        var directoryID: UUID
        var ownerName: String
        var ownerEmails: [String]
        var card: Card
    }

    private var entries: [PersistentIdentifier: Entry] = [:]
    public init() {}

    public func card(for session: RecordingSession, index: LibraryCard.PeopleIndex, ownerName: String, ownerEmails: [String] = []) -> Card {
        if var entry = entries[session.id], entry.updatedAt == session.updatedAt {
            if entry.directoryID != index.id || entry.ownerName != ownerName || entry.ownerEmails != ownerEmails {
                entry.card.people = Self.speakerFirstPeople(participants: entry.participants, speakers: entry.speakers,
                                                           index: index, ownerName: ownerName, ownerEmails: ownerEmails)
                entry.directoryID = index.id
                entry.ownerName = ownerName
                entry.ownerEmails = ownerEmails
                entries[session.id] = entry
            }
            return entry.card
        }
        let title = LibraryCard.displayTitle(SessionTitle.display(session.title, createdAt: session.createdAt))
        let summary = session.note?.summaryMarkdown
        let lead = LibraryCard.lead(fromSummary: summary)
        var firstSpoken: [String: TimeInterval] = [:]
        for segment in session.segments {
            if let name = segment.speakerKey {
                firstSpoken[name] = min(firstSpoken[name] ?? segment.start, segment.start)
            }
        }
        let speakers = firstSpoken.keys.sorted {
            firstSpoken[$0] == firstSpoken[$1] ? $0 < $1 : firstSpoken[$0]! < firstSpoken[$1]!
        }
        let participants = session.participants
        let card = Card(title: title, lead: lead, summary: summary, topic: LibraryCard.topic(title: title, gist: lead),
                        people: Self.speakerFirstPeople(participants: participants, speakers: speakers,
                                                        index: index, ownerName: ownerName, ownerEmails: ownerEmails))
        entries[session.id] = Entry(updatedAt: session.updatedAt, speakers: speakers, participants: participants,
                                   directoryID: index.id, ownerName: ownerName, ownerEmails: ownerEmails, card: card)
        return card
    }

    private static func speakerFirstPeople(participants: [MeetingParticipant], speakers: [String],
                                           index: LibraryCard.PeopleIndex, ownerName: String, ownerEmails: [String]) -> [LibraryCard.Person] {
        let allPeople = LibraryCard.people(participants: participants, speakerKeys: speakers,
                                           ownerName: ownerName, index: index, ownerEmails: ownerEmails)
        let spokenIDs = Set(LibraryCard.people(participants: [], speakerKeys: speakers,
                                               ownerName: ownerName, index: index, ownerEmails: ownerEmails).map(\.id))
        // Reorder the merged rows, so an invite's email and portrait survive when its speaker is matched.
        return allPeople.filter { spokenIDs.contains($0.id) } + allPeople.filter { !spokenIDs.contains($0.id) }
    }

    public func retain(sessionIDs: Set<PersistentIdentifier>) {
        entries = entries.filter { sessionIDs.contains($0.key) }
    }
}
#endif
