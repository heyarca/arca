import SwiftUI
import SwiftData
import ArcaVoiceKit

/// Resolve the live recording at presentation time instead of retaining a deleted model.
struct RecordingDestination<Unavailable: View>: View {
    @Query private var recordings: [RecordingSession]
    @ViewBuilder var unavailable: () -> Unavailable

    init(directory: String, @ViewBuilder unavailable: @escaping () -> Unavailable) {
        _recordings = Query(filter: #Predicate<RecordingSession> { $0.directoryName == directory })
        self.unavailable = unavailable
    }

    var body: some View {
        Group {
            if let recording = recordings.first {
                SessionDetailView(session: recording)
                    .id(recording.persistentModelID)
            } else {
                unavailable()
            }
        }
    }
}
