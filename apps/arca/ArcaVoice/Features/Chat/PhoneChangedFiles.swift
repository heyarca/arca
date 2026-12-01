import Foundation
import ArcaVoiceKit

/// The files a Mac chat turn changed, as the paired Mac reports them: paths and line counts only,
/// capped at 50 files (`count` is the real total). Read-only on the phone: no diff, no undo.
struct PhoneChangedFiles: Codable, Equatable {
    struct File: Codable, Equatable, Identifiable {
        let path: String
        let additions: Int
        let deletions: Int

        var id: String { path }
        /// The file name shown in bold; the folder goes beside it in small type.
        var name: String { (path as NSString).lastPathComponent }
        var folder: String { (path as NSString).deletingLastPathComponent }
        var added: String { "+\(additions)" }
        var removed: String { "\u{2212}\(deletions)" }
    }

    let count: Int
    let files: [File]

    /// "바뀐 파일 3개" / "3 files changed", following the app language.
    var title: String { L("바뀐 파일 \(count)개", count == 1 ? "1 file changed" : "\(count) files changed") }

    /// Files the Mac did not list because of the cap.
    var hidden: Int { max(0, count - files.count) }
    var hiddenLabel: String? { hidden > 0 ? L("외 \(hidden)개", "and \(hidden) more") : nil }
}
