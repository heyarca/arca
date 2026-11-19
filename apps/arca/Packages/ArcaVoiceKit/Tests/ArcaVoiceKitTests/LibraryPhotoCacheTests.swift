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
        for path in ["offline", "cancelled", "server", "timed-out", "rate-limited"] {
            let url = "https://example.test/\(path)"
            await cache.load(url)
            XCTAssertNil(cache.image(url))
            XCTAssertEqual(PhotoProtocol.count(path), 1, path)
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
            await cache.load(url)
            XCTAssertNil(cache.image(url))
            XCTAssertEqual(PhotoProtocol.count(path), 1, path)
        }
        await cache.load("http://example.test/insecure")
        XCTAssertEqual(PhotoProtocol.count("insecure"), 0)

        let started = expectation(description: "stream started")
        let stopped = expectation(description: "cancelled stream stopped")
        PhotoProtocol.pause(started: started, stopped: stopped)
        let url = "https://example.test/task-cancel"
        let task = Task { await cache.load(url) }
        await fulfillment(of: [started], timeout: 5)
        task.cancel()
        await task.value
        await fulfillment(of: [stopped], timeout: 5)
        XCTAssertNil(cache.image(url))
        await cache.load(url)
        XCTAssertNotNil(cache.image(url))
        XCTAssertEqual(PhotoProtocol.count("task-cancel"), 2)
    }
}

private final class PhotoProtocol: URLProtocol, @unchecked Sendable {
    private static let lock = NSLock()
    nonisolated(unsafe) private static var counts: [String: Int] = [:]
    nonisolated(unsafe) private static var started: XCTestExpectation?
    nonisolated(unsafe) private static var stopped: XCTestExpectation?
    static func pause(started: XCTestExpectation, stopped: XCTestExpectation) {
        lock.lock(); defer { lock.unlock() }
        self.started = started
        self.stopped = stopped
    }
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
        let status = switch (path, attempt) {
        case ("missing", _): 404
        case ("server", 1): 503
        case ("timed-out", 1): 408
        case ("rate-limited", 1): 429
        default: 200
        }
        let headers = path == "large-header" ? ["Content-Length": String(LibraryPhotoCache.maxBytes + 1)] : [:]
        let response = HTTPURLResponse(url: request.url!, statusCode: status, httpVersion: "HTTP/1.1", headerFields: headers)!
        client?.urlProtocol(self, didReceive: response, cacheStoragePolicy: .notAllowed)
        if path == "task-cancel", attempt == 1 {
            client?.urlProtocol(self, didLoad: Data([0]))
            Self.lock.lock(); let started = Self.started; Self.started = nil; Self.lock.unlock()
            started?.fulfill()
            return
        }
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
    override func stopLoading() {
        guard request.url?.lastPathComponent == "task-cancel" else { return }
        Self.lock.lock(); let stopped = Self.stopped; Self.stopped = nil; Self.lock.unlock()
        stopped?.fulfill()
    }
}
#endif
