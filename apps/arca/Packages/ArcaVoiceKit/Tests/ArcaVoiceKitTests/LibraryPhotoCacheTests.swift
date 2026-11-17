#if os(macOS)
import XCTest
import AppKit
@testable import ArcaVoiceCore

final class LibraryPhotoCacheTests: XCTestCase {
    @MainActor
    func testRetriesTransientFailuresButRemembersDefiniteFailures() async throws {
        let configuration = URLSessionConfiguration.ephemeral
        configuration.protocolClasses = [PhotoProtocol.self]
        let session = URLSession(configuration: configuration)
        defer { session.invalidateAndCancel() }
        let cache = LibraryPhotoCache(session: session)
        PhotoProtocol.reset()
        for path in ["offline", "cancelled", "server"] {
            let url = "https://example.test/\(path)"
            await cache.load(url)
            XCTAssertNil(cache.image(url))
            await cache.load(url)
            XCTAssertNotNil(cache.image(url))
            XCTAssertEqual(PhotoProtocol.count(path), 2)
            XCTAssertLessThanOrEqual(cache.image(url)!.size.width, CGFloat(LibraryPhotoCache.maxPixels))
            await cache.load(url)
            XCTAssertEqual(PhotoProtocol.count(path), 2)
        }
        for path in ["missing", "invalid"] {
            let url = "https://example.test/\(path)"
            await cache.load(url)
            await cache.load(url)
            XCTAssertNil(cache.image(url))
            XCTAssertEqual(PhotoProtocol.count(path), 1)
        }
        for path in ["large-header", "large-body"] {
            let url = "https://example.test/\(path)"
            await cache.load(url)
            XCTAssertNil(cache.image(url))
        }
        await cache.load("http://example.test/insecure")
        XCTAssertEqual(PhotoProtocol.count("insecure"), 0)
    }
}

private final class PhotoProtocol: URLProtocol, @unchecked Sendable {
    private static let lock = NSLock()
    nonisolated(unsafe) private static var counts: [String: Int] = [:]
    static func reset() { lock.lock(); defer { lock.unlock() }; counts = [:] }
    static func count(_ path: String) -> Int { lock.lock(); defer { lock.unlock() }; return counts[path] ?? 0 }
    override class func canInit(with request: URLRequest) -> Bool { true }
    override class func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() {
        let path = request.url!.lastPathComponent
        Self.lock.lock()
        Self.counts[path, default: 0] += 1
        let attempt = Self.counts[path]!
        Self.lock.unlock()
        if attempt == 1, path == "offline" || path == "cancelled" {
            client?.urlProtocol(self, didFailWithError: URLError(path == "offline" ? .notConnectedToInternet : .cancelled))
            return
        }
        let status = path == "missing" ? 404 : (path == "server" && attempt == 1 ? 503 : 200)
        let headers = path == "large-header" ? ["Content-Length": String(LibraryPhotoCache.maxBytes + 1)] : [:]
        let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers)!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        let data: Data
        if path == "invalid" { data = Data("not an image".utf8) }
        else if path == "large-body" { data = Data(repeating: 0, count: LibraryPhotoCache.maxBytes + 1) }
        else {
            let bitmap = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: 300, pixelsHigh: 150,
                bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
            data = bitmap.representation(using: .png, properties: [:])!
        }
        client?.urlProtocol(self, didLoad: data)
        client?.urlProtocolDidFinishLoading(self)
    }
    override func stopLoading() {}
}
#endif
