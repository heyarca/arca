#if os(macOS)
import SwiftUI
import AppKit
import ArcaVoiceKit

/// The meeting's topic as a line glyph on a rounded ARCA-orange tile.
struct LibraryTopicTile: View {
    let topic: LibraryCard.Topic
    var size: CGFloat = 32

    var body: some View {
        Image(systemName: topic.symbol)
            .font(.system(size: size * 0.44, weight: .medium))
            .foregroundStyle(ArcaTheme.o1)
            .frame(width: size, height: size)
            .background(ArcaTheme.ember.opacity(0.14), in: RoundedRectangle(cornerRadius: size * 0.32, style: .continuous))
            .help(topic.label)
            .accessibilityLabel(topic.label)
    }
}

/// Up to three overlapping faces, then "+N". A photo when ARCA knows the
/// person, their initials otherwise.
struct LibraryParticipantStack: View {
    let people: [LibraryCard.Person]
    var size: CGFloat = 22
    var limit = 3
    @State private var directory = LibraryPeopleDirectory.shared

    var body: some View {
        HStack(spacing: -size * 0.3) {
            ForEach(people.prefix(limit)) { person in
                ProfileIdentityAvatar(name: person.name, photo: person.photoURL.flatMap(directory.photo),
                                      personID: person.colorKey, size: size)
                    .overlay(Circle().stroke(ArcaTheme.surface, lineWidth: 2).padding(-1))
                    .task(id: person.photoURL) {
                        if let url = person.photoURL { await directory.loadPhoto(url) }
                    }
            }
            if people.count > limit {
                Text(verbatim: "+\(people.count - limit)")
                    .arcaTypography(size: 10, lineHeight: 12, weight: .semibold)
                    .foregroundStyle(ArcaTheme.dim)
                    .monospacedDigit()
                    .frame(minWidth: size, minHeight: size)
                    .background(ArcaTheme.surface3, in: Capsule())
                    .overlay(Capsule().stroke(ArcaTheme.surface, lineWidth: 2).padding(-1))
            }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(people.map(\.name).joined(separator: ", "))
    }
}

/// People ARCA knows (people notes and Connect cards), loaded once per launch
/// so every Library card can put a face to a name without its own request.
@MainActor @Observable
final class LibraryPeopleDirectory {
    static let shared = LibraryPeopleDirectory()

    private(set) var known: [LibraryCard.KnownPerson] = []
    /// Downloaded once and shared, so scrolling the list never refetches a face.
    private var photos: [String: Data] = [:]
    private var photoRequests: Set<String> = []
    private var loading = false
    private var loadedAt: Date?

    func photo(_ url: String) -> Data? { photos[url] }

    func loadPhoto(_ url: String) async {
        guard photos[url] == nil, !photoRequests.contains(url), let remote = URL(string: url) else { return }
        photoRequests.insert(url)
        guard let (data, response) = try? await URLSession.shared.data(from: remote),
              (response as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? true,
              NSImage(data: data) != nil else {
            // Left in `photoRequests`: a broken photo stays initials instead of retrying per row.
            return
        }
        photos[url] = data
    }

    /// Refreshes at most every ten minutes; a failed fetch keeps what was there.
    func loadIfNeeded() async {
        if loading { return }
        if let loadedAt, Date.now.timeIntervalSince(loadedAt) < 600 { return }
        loading = true
        defer { loading = false }
        guard let people = await PeopleClient.list(limit: 500) else { return }
        known = people.map {
            LibraryCard.KnownPerson(id: $0.id, name: $0.name, emails: $0.emails, photoURL: $0.photoUrl)
        }
        loadedAt = .now
    }

    #if DEBUG
    func setPreviewPeople(_ people: [LibraryCard.KnownPerson], photos: [String: Data]) {
        known = people
        self.photos.merge(photos) { $1 }
        loadedAt = .now
    }
    #endif
}

extension LibraryCard {
    /// Everything the Library card reads off a session, in one pass.
    @MainActor
    static func people(for session: RecordingSession, known: [KnownPerson]) -> [Person] {
        var speakers: [String] = []
        for segment in session.segments.sorted(by: { $0.start < $1.start }) {
            if let key = segment.speakerKey, !speakers.contains(key) { speakers.append(key) }
        }
        let allPeople = people(participants: session.participants, speakerKeys: speakers,
                               ownerName: RecordingCoordinator.ownerName, known: known)
        let spokenIDs = Set(people(participants: [], speakerKeys: speakers,
                                   ownerName: RecordingCoordinator.ownerName, known: known).map(\.id))
        // Keep invitees, but let the people named in the transcript lead the card.
        return allPeople.filter { spokenIDs.contains($0.id) }
            + allPeople.filter { !spokenIDs.contains($0.id) }
    }
}
#endif
