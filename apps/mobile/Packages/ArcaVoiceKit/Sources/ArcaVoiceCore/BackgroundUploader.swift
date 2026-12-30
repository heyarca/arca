#if os(iOS)
import Foundation
import Synchronization

/// Uploads a request whose body is already a file, through a background
/// `URLSession`.
///
/// The transcription pass is a multi-minute upload. It used to run on
/// `URLSession.shared` under a `beginBackgroundTask` assertion, which iOS grants
/// for roughly 30 seconds — nowhere near one chunk's 600-second request timeout,
/// let alone several of them. The moment the phone went into a pocket the upload
/// was killed and the session was left stranded.
///
/// A background session is performed out of process by `nsurlsessiond`: the
/// transfer continues while the app is suspended, and with
/// `sessionSendsLaunchEvents` iOS relaunches the app to hand back the result via
/// `application(_:handleEventsForBackgroundURLSession:completionHandler:)`.
///
/// Scope, stated honestly: this survives *suspension*, which is the failure the
/// users hit. It does not resume a single in-flight upload across a full
/// *termination* — the awaiting continuation dies with the process, and
/// reattributing an orphaned response to its chunk would need a persistent
/// upload ledger plus chunk files in durable storage (they are exported into the
/// purgeable temporary directory today). That case is covered instead by the
/// session row staying in `.processing`, which `SessionRecovery.needsFinalPass`
/// picks up on the next launch — including a background launch — and redoes from
/// the intact audio.
public final class BackgroundUploader: NSObject, @unchecked Sendable {
    public static let shared = BackgroundUploader()

    /// One identifier per process. Recreating the session with the same
    /// identifier at launch is what lets iOS deliver work finished while the app
    /// was away, so this must stay stable across releases.
    public static let sessionIdentifier = "com.thezone.arca.voice.transcribe-upload"

    /// Bounded so a wedged transfer eventually fails instead of hanging for the
    /// 7-day default.
    private static let resourceTimeout: TimeInterval = 3600

    private final class Waiter {
        var body = Data()
        var continuation: CheckedContinuation<(Data, URLResponse), Error>?
    }

    private let lock = NSLock()
    private var waiters: [Int: Waiter] = [:]
    /// Response bodies by task, kept for tasks that outlive their waiter.
    private let bodies = Mutex<[Int: Data]>([:])
    private var launchCompletion: (@Sendable () -> Void)?
    private var session: URLSession!

    private override init() {
        super.init()
        let config = URLSessionConfiguration.background(withIdentifier: Self.sessionIdentifier)
        config.sessionSendsLaunchEvents = true
        // Discretionary transfers get deferred to "a convenient time", which for
        // a meeting the user just finished is the wrong trade.
        config.isDiscretionary = false
        config.allowsCellularAccess = true
        config.timeoutIntervalForResource = Self.resourceTimeout
        session = URLSession(configuration: config, delegate: self, delegateQueue: nil)
        // Uploads queued by an older build carry no label and nobody will
        // ever read their answer; left alone, `nsurlsessiond` replays them for
        // hours (the same meeting's chunks arriving at the server again and
        // again while the app sat closed). Labeled ones are kept — their
        // results land in `UploadResultCache`.
        session.getAllTasks { tasks in
            for task in tasks where (task.taskDescription ?? "").isEmpty { task.cancel() }
        }
    }

    static let uncachedMarker = "-"

    /// Recreates the shared session if it was torn down, so a background launch
    /// has somewhere to deliver its events. Cheap and idempotent.
    public static func prepareForBackgroundLaunch() {
        _ = shared
    }

    /// - Parameter cacheKey: where a 2xx body goes in `UploadResultCache` if it
    ///   arrives after its caller is gone (app killed, pass cancelled). Rides in
    ///   the task's `taskDescription`, which `nsurlsessiond` keeps across a
    ///   relaunch, so the result of a transfer iOS finished while ARCA was dead
    ///   is kept for the next pass instead of thrown away.
    public func upload(_ request: URLRequest, bodyFile: URL, cacheKey: UploadResultCache.Key? = nil) async throws -> (Data, URLResponse) {
        let task = session.uploadTask(with: request, fromFile: bodyFile)
        // Always set, so the launch sweep below can tell this build's tasks
        // from the unlabeled leftovers of older ones.
        task.taskDescription = cacheKey?.taskDescription ?? Self.uncachedMarker
        let waiter = Waiter()
        bodies.withLock { $0[task.taskIdentifier] = Data() }
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                waiter.continuation = continuation
                lock.lock()
                waiters[task.taskIdentifier] = waiter
                lock.unlock()
                // Cancelled before the waiter was registered: the task's
                // completion may already have come and gone with nobody to
                // tell, so answer here rather than wait forever.
                if Task.isCancelled, let waiter = take(task.taskIdentifier), let pending = waiter.continuation {
                    waiter.continuation = nil
                    task.cancel()
                    pending.resume(throwing: CancellationError())
                    return
                }
                task.resume()
            }
        } onCancel: {
            // A cancelled pass must not leave its upload queued in the daemon:
            // those are what replayed old chunks hours later.
            task.cancel()
        }
    }

    /// Takes back what an earlier launch handed to iOS for a recording that is
    /// being deleted. Its answers would be kept for nobody.
    public func cancelUploads(recording: String) {
        session.getAllTasks { tasks in
            for task in tasks where UploadResultCache.Key(taskDescription: task.taskDescription)?
                .belongs(to: recording) == true { task.cancel() }
        }
    }

    /// Stored by the app delegate; called once the session says it has delivered
    /// everything it finished while the app was suspended or terminated.
    public func setLaunchCompletionHandler(_ handler: @escaping @Sendable () -> Void) {
        lock.lock()
        launchCompletion = handler
        lock.unlock()
    }

    private func take(_ identifier: Int) -> Waiter? {
        lock.lock()
        defer { lock.unlock() }
        return waiters.removeValue(forKey: identifier)
    }
}

extension BackgroundUploader: URLSessionDataDelegate {
    /// Upload tasks are data tasks: a background session hands the response body
    /// back here rather than through a completion handler.
    public func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        lock.lock()
        waiters[dataTask.taskIdentifier]?.body.append(data)
        lock.unlock()
        bodies.withLock { $0[dataTask.taskIdentifier, default: Data()].append(data) }
    }

    public func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        let body = bodies.withLock { $0.removeValue(forKey: task.taskIdentifier) } ?? Data()
        guard let waiter = take(task.taskIdentifier),
              let continuation = waiter.continuation else {
            // No waiter: this task finished while the app was not running (or
            // after its pass was cancelled). Keep a good answer for the next
            // pass — it was paid for — instead of re-uploading the chunk.
            UploadResultCache.shared.storeRecoveredResponse(
                body, taskDescription: task.taskDescription, response: task.response, error: error)
            return
        }
        waiter.continuation = nil
        if let error {
            continuation.resume(throwing: error)
        } else if let response = task.response {
            continuation.resume(returning: (waiter.body, response))
        } else {
            continuation.resume(throwing: URLError(.badServerResponse))
        }
    }

    public func urlSessionDidFinishEvents(forBackgroundURLSession session: URLSession) {
        lock.lock()
        let handler = launchCompletion
        launchCompletion = nil
        lock.unlock()
        guard let handler else { return }
        DispatchQueue.main.async { handler() }
    }
}
#endif
