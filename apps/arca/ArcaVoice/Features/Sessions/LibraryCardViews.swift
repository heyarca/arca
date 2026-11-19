#if os(macOS)
import SwiftUI
import AppKit
import ArcaVoiceKit

/// The meeting's topic as a line glyph on a rounded ARCA-orange tile.
struct LibraryTopicTile: View {
    let topic: LibraryCard.Topic
    var capture: LibraryCard.Capture? = nil
    var size: CGFloat = 32

    var body: some View {
        Image(systemName: capture?.symbol ?? topic.symbol)
            .font(.system(size: size * 0.44, weight: .medium))
            .foregroundStyle(ArcaTheme.o1)
            .frame(width: size, height: size)
            .background(ArcaTheme.ember.opacity(0.14), in: RoundedRectangle(cornerRadius: size * 0.32, style: .continuous))
            .help(capture?.label ?? topic.label)
            .accessibilityLabel(capture?.label ?? topic.label)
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
                Group {
                    if let photo = person.photoURL.flatMap(directory.photo) {
                        Image(nsImage: photo).resizable().scaledToFill()
                            .frame(width: size, height: size).clipShape(Circle())
                    } else {
                        ProfileIdentityAvatar(name: person.name, photo: nil, personID: person.colorKey, size: size)
                    }
                }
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

    private(set) var known: [LibraryCard.KnownPerson] = [] {
        didSet { index = LibraryCard.PeopleIndex(known) }
    }
    private(set) var index = LibraryCard.PeopleIndex([])
    private(set) var ownerEmails: [String] = []
    private let photoCache = LibraryPhotoCache()
    private var loading = false
    private var loadedAt: Date?
    #if DEBUG
    private var previewOnly = false
    #endif

    func photo(_ url: String) -> NSImage? { photoCache.image(url) }

    func loadPhoto(_ url: String) async {
        #if DEBUG
        guard !previewOnly else { return }
        #endif
        await photoCache.load(url)
    }

    /// Refreshes at most every ten minutes; a failed fetch keeps what was there.
    func loadIfNeeded() async {
        #if DEBUG
        guard !previewOnly else { return }
        #endif
        ownerEmails = [AccountStore.current().email, AccountDefaults.string("cloudAccountEmail")].compactMap { $0 }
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
        previewOnly = true
        known = people
        photoCache.setPreviewPhotos(photos)
    }
    #endif
}

#endif
