#if os(macOS)
import AppKit
import ImageIO
import UniformTypeIdentifiers

/// Pulls an image out of a pasteboard (⌘V) or a drop, as the bounded JPEG the
/// chat already sends to the model.
///
/// A screenshot copied with ⌘⌃⇧4 lands as raw PNG/TIFF bytes with no file
/// behind it; an image copied in Finder or dragged in is a file URL. Both
/// become the same attachment, so paste, drop and the + button all feed one
/// send path.
public enum ChatImagePaste {
    public static func isPasteShortcut(characters: String?, modifiers: NSEvent.ModifierFlags) -> Bool {
        modifiers.intersection([.command, .shift, .option, .control]) == .command
            && characters?.lowercased() == "v"
    }

    /// Longest side of the attached JPEG — matches the + button's downscale.
    public static let maxPixels = 1600

    /// What a pasteboard holds that matters here — read once, so the decision
    /// below is plain data and testable without a window server.
    public struct Contents: Sendable {
        public var fileURLs: [URL]
        public var hasText: Bool
        /// Raw image bytes in pasteboard preference order (PNG, TIFF, JPEG, HEIC).
        public var imageData: [Data]

        public init(fileURLs: [URL] = [], hasText: Bool = false, imageData: [Data] = []) {
            self.fileURLs = fileURLs
            self.hasText = hasText
            self.imageData = imageData
        }

        public init(_ pasteboard: NSPasteboard) {
            let types = pasteboard.types ?? []
            fileURLs = types.contains(.fileURL)
                ? (pasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]) ?? []
                : []
            hasText = types.contains(.string)
            imageData = []
            if fileURLs.isEmpty, !types.contains(.fileURL), !hasText,
               let type = imageTypes.first(where: types.contains), let data = pasteboard.data(forType: type) {
                imageData = [data]
            }
        }

        /// True when ⌘V should attach instead of pasting text. A copied file
        /// decides by its type; otherwise plain text wins — rich text copied
        /// from a web page also carries images.
        public var hasImage: Bool {
            if !fileURLs.isEmpty {
                return fileURLs.contains { UTType(filenameExtension: $0.pathExtension)?.conforms(to: .image) == true }
            }
            return !hasText && !imageData.isEmpty
        }

        /// A copied file wins over raw bytes: Finder puts the file's icon on the
        /// pasteboard as TIFF too, and the icon is not what the user meant. A
        /// copied file that isn't an image therefore attaches nothing.
        public var jpeg: Data? {
            guard hasImage else { return nil }
            if !fileURLs.isEmpty { return fileURLs.lazy.compactMap(ChatImagePaste.jpeg(fromFile:)).first }
            return imageData.lazy.compactMap(ChatImagePaste.jpeg(fromImageData:)).first
        }
    }

    private static let imageTypes: [NSPasteboard.PasteboardType] = [
        .png, .tiff, NSPasteboard.PasteboardType(UTType.jpeg.identifier),
        NSPasteboard.PasteboardType(UTType.heic.identifier),
    ]

    public static func jpeg(fromFile url: URL) -> Data? {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let source = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        return jpeg(from: source)
    }

    public static func jpeg(fromImageData data: Data) -> Data? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil) else { return nil }
        return jpeg(from: source)
    }

    private static func jpeg(from source: CGImageSource) -> Data? {
        guard CGImageSourceGetCount(source) > 0,
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: maxPixels,
              ] as CFDictionary) else { return nil }
        let bitmap = NSBitmapImageRep(cgImage: image)
        return bitmap.representation(using: .jpeg, properties: [.compressionFactor: 0.7])
    }
}
#endif
