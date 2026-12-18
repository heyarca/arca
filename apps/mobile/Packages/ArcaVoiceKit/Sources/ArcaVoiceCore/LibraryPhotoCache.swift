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
            let result = try await Self.download(url, session: session)
            try Task.checkCancellation()
            switch result {
            case .data(let data):
                if let image = Self.thumbnail(data) { images[address] = image }
                else { rejected.insert(address) }
            case .rejected: rejected.insert(address)
            case .retry: break
            }
        } catch {
            // Cancellation, offline responses and server errors may succeed on a later appearance.
        }
    }

    private enum Download: Sendable {
        case data(Data), rejected, retry
    }

    private nonisolated static func download(_ url: URL, session: URLSession) async throws -> Download {
        let (bytes, response) = try await session.bytes(from: url, delegate: HTTPSRedirects())
        defer { bytes.task.cancel() }
        guard let response = response as? HTTPURLResponse else { return .retry }
        if response.statusCode == 408 || response.statusCode == 429 { return .retry }
        if (400..<500).contains(response.statusCode) { return .rejected }
        guard (200..<300).contains(response.statusCode) else { return .retry }
        guard response.expectedContentLength <= maxBytes else { return .rejected }
        var data = Data()
        for try await byte in bytes {
            try Task.checkCancellation()
            guard data.count < maxBytes else { return .rejected }
            data.append(byte)
        }
        return .data(data)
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
