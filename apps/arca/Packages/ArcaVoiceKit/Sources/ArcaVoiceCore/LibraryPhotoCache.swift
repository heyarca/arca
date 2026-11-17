#if os(macOS)
import AppKit
import ImageIO
import Observation

@MainActor @Observable
public final class LibraryPhotoCache {
    public nonisolated static let maxBytes = 2 * 1024 * 1024
    public nonisolated static let maxPixels = 96
    private var images: [String: NSImage] = [:]
    private var loading: Set<String> = []
    private var rejected: Set<String> = []
    private let session: URLSession

    public init(session: URLSession = .shared) { self.session = session }
    public func image(_ url: String) -> NSImage? { images[url] }

    public func load(_ address: String) async {
        guard images[address] == nil, !loading.contains(address), !rejected.contains(address),
              let url = URL(string: address), url.scheme?.lowercased() == "https", url.host != nil else { return }
        loading.insert(address)
        defer { loading.remove(address) }
        do {
            let (bytes, response) = try await session.bytes(from: url, delegate: HTTPSRedirects())
            guard let response = response as? HTTPURLResponse else { return }
            if (400..<500).contains(response.statusCode) {
                rejected.insert(address)
                return
            }
            guard (200..<300).contains(response.statusCode), response.expectedContentLength <= Self.maxBytes else { return }
            var data = Data()
            for try await byte in bytes {
                try Task.checkCancellation()
                guard data.count < Self.maxBytes else { return }
                data.append(byte)
            }
            try Task.checkCancellation()
            if let image = Self.thumbnail(data) { images[address] = image }
            else { rejected.insert(address) }
        } catch {
            // Cancellation, offline responses and server errors may succeed on a later appearance.
        }
    }

    private static func thumbnail(_ data: Data) -> NSImage? {
        guard let source = CGImageSourceCreateWithData(data as CFData, nil),
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                kCGImageSourceCreateThumbnailFromImageAlways: true,
                kCGImageSourceCreateThumbnailWithTransform: true,
                kCGImageSourceThumbnailMaxPixelSize: maxPixels,
              ] as CFDictionary) else { return nil }
        return NSImage(cgImage: image, size: NSSize(width: image.width, height: image.height))
    }

    #if DEBUG
    public func setPreviewPhotos(_ photos: [String: Data]) {
        for (url, data) in photos { images[url] = Self.thumbnail(data) }
    }
    #endif
}

private final class HTTPSRedirects: NSObject, URLSessionTaskDelegate, Sendable {
    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void) {
        completionHandler(request.url?.scheme?.lowercased() == "https" ? request : nil)
    }
}
#endif
