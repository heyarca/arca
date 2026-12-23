import ArcaVoiceCore
import CryptoKit
import Foundation
import Synchronization

/// This preference only applies to the on-device transcription setting.
/// The larger model runs on saved audio. Previews use Nano or Apple Speech.
public enum CohereSelection: String, Sendable {
    case apple, nano, full

    // The session directory survives interrupted capture and automatic retries.
    // Keep the choice beside the audio, off the transcript relay.
    private static let filename = ".on-device-transcription"

    // Session directory names are UUIDs. The sandbox prefix can change on update.
    private static func pendingKey(_ directory: URL) -> String {
        let id = SHA256.hash(data: Data(directory.lastPathComponent.utf8))
        return "pendingLocalTranscription." + Data(id).base64EncodedString()
    }

    public func save(in directory: URL) throws {
        let key = Self.pendingKey(directory)
        UserDefaults.standard.set(rawValue, forKey: key)
        try Data(rawValue.utf8).write(to: directory.appendingPathComponent(Self.filename), options: .atomic)
        UserDefaults.standard.removeObject(forKey: key)
    }

    /// The user wants the cloud for this recording after all.
    public static func forget(in directory: URL) {
        try? FileManager.default.removeItem(at: directory.appendingPathComponent(filename))
        UserDefaults.standard.removeObject(forKey: pendingKey(directory))
    }

    public static func saved(in directory: URL, recording: String? = nil) -> Self? {
        if let recording { return Self(rawValue: recording) ?? .apple }
        let marker = directory.appendingPathComponent(filename)
        do {
            return Self(rawValue: try String(contentsOf: marker, encoding: .utf8)) ?? .apple
        } catch CocoaError.fileReadNoSuchFile {
            guard let raw = UserDefaults.standard.string(forKey: pendingKey(directory)) else { return nil }
            return Self(rawValue: raw) ?? .apple
        } catch {
            // A locked or damaged preference must never opt the file into cloud transcription.
            return .apple
        }
    }

    public func plan(installed: Set<CohereModel>) -> (live: CohereModel?, final: CohereModel?) {
        guard self != .apple else { return (nil, nil) }
        let live: CohereModel? = installed.contains(.nano) ? .nano : nil
        return (live, self == .full && installed.contains(.full) ? .full : live)
    }
}

public enum CohereAssetError: LocalizedError {
    case insufficientSpace, invalidFile, busy, unsupported

    public var errorDescription: String? {
        switch self {
        case .insufficientSpace: L("저장 공간을 확보한 뒤 다시 시도해 주세요.", "Free up some storage and try again.")
        case .invalidFile: L("파일을 확인할 수 없어서 설치하지 않았어요.", "The model failed verification and wasn't installed.")
        case .busy: L("다른 모델을 받고 있어요.", "Another model is downloading.")
        case .unsupported: L("이 기기에서는 이 모델을 쓸 수 없어요.", "This model isn't supported on this device.")
        }
    }
}

struct CohereAsset: Sendable {
    /// Its path in the model's folder.
    let name: String
    /// The folder it has in the repository besides that.
    var remote = ""
    let bytes: Int
    let sha256: String

    func isIn(_ folder: URL) -> Bool {
        (try? folder.appendingPathComponent(name).resourceValues(forKeys: [.fileSizeKey]).fileSize) == bytes
    }

    func verify(_ file: URL) throws {
        guard try file.resourceValues(forKeys: [.fileSizeKey]).fileSize == bytes else {
            throw CohereAssetError.invalidFile
        }
        let input = try FileHandle(forReadingFrom: file)
        defer { try? input.close() }
        var hash = SHA256()
        while let data = try input.read(upToCount: 1_048_576), !data.isEmpty {
            try Task.checkCancellation()
            hash.update(data: data)
        }
        guard hash.finalize().map({ String(format: "%02x", $0) }).joined() == sha256 else {
            throw CohereAssetError.invalidFile
        }
    }
}

/// One downloadable model: where it comes from and what has to arrive.
struct ModelFiles: Sendable {
    let folder: URL
    let baseURL: URL
    let assets: [CohereAsset]

    /// Only fully verified directories are published to this path.
    var installed: Bool { assets.allSatisfy { $0.isIn(folder) } }

    func fits(bytesAvailable: Int64) -> Bool {
        let required = assets.reduce(0) { $0 + $1.bytes } + 512 * 1_024 * 1_024
        return bytesAvailable >= Int64(required)
    }

    func fits(important: Int64?, filesystem: Int64?) -> Bool {
        // A volume may report zero for important usage while direct capacity is available.
        if let important, important > 0 { return fits(bytesAvailable: important) }
        guard let filesystem else { return false }
        return fits(bytesAvailable: filesystem)
    }
}

extension CohereModel {
    var files: ModelFiles { ModelFiles(folder: folder, baseURL: baseURL, assets: assets + [Self.wordTimes]) }

    /// What the word times need. A model without it still transcribes, so its
    /// absence doesn't make an earlier download count as missing.
    static let wordTimes = CohereAsset(name: "alignment.json", bytes: 599_106,
                                       sha256: "8d9588869cf05c4244e33fd797fafb38677d30ff9fc18f27f50a805d228551f3")

    static func timesWords(in folder: URL) -> Bool { wordTimes.isIn(folder) }

    var revision: String {
        switch self {
        case .nano: "e8dfa935828fb05f1bd5cb79ab25fa544ba460f4"
        case .full: "28653b354d35fb964ddb6d894d9990d6422f0dc0"
        }
    }

    var baseURL: URL {
        let repository = self == .nano
            ? "mmimazin/cohere-transcribe-2.0-nano-ios" : "Muesli-HQ/cohere-transcribe-2.0-metal-q8q4"
        let prefix = self == .nano ? "8bit/" : ""
        return URL(string: "https://huggingface.co/\(repository)/resolve/\(revision)/\(prefix)")!
    }

    var assets: [CohereAsset] {
        [
            CohereAsset(name: "index.json", bytes: self == .nano ? 93_690 : 181_231,
                        sha256: self == .nano
                            ? "af3daac0b9a218d74a8322bbe0f0896d6de3fcbc5a801ad195973d39fe0bb9e0"
                            : "2d61820cee343bec6c8cc7f587ccc87dd4fb8d1ba2fa9dd4dc4095bdf3ce2838"),
            CohereAsset(name: "vocab.json", bytes: 170_589,
                        sha256: "71fdbd5e26b07d5310d59ab46e3dda6e2bc9f143e9ed21a4c47b14ab1604517e"),
            CohereAsset(name: "weights.bin", bytes: weightsSize,
                        sha256: self == .nano
                            ? "611d35c61de34ddea2b4671a5b60ee4dd01d93dd563df1a953e6f509bd55629e"
                            : "86679bb806e381f26bdfd236b4a13e85e1845bccf8cea9a63557d2a0a9503a36")
        ]
    }

    public var folder: URL {
        URL.applicationSupportDirectory.appending(path: "SpeechModels/\(rawValue)-\(revision)", directoryHint: .isDirectory)
    }

    public var installed: Bool { ModelFiles(folder: folder, baseURL: baseURL, assets: assets).installed }
}

public actor CohereModelStore {
    public static let shared = CohereModelStore()
    private var installing = false

    public func install(_ model: CohereModel, progress: @escaping @Sendable (Double) -> Void) async throws {
        guard model.supported else { throw CohereAssetError.unsupported }
        guard !installing else { throw CohereAssetError.busy }
        guard !model.installed else { return }
        installing = true
        defer { installing = false }
        try await install(model.files, progress: progress)
    }

    /// The speaker model, and the word times that a Cohere model from an
    /// earlier download lacks.
    public func installSpeakers(progress: @escaping @Sendable (Double) -> Void) async throws {
        guard !installing else { throw CohereAssetError.busy }
        installing = true
        defer { installing = false }
        for model in CohereModel.allCases where model.installed && !CohereModel.timesWords(in: model.folder) {
            let file = model.folder.deletingLastPathComponent().appendingPathComponent(".incoming-words")
            try? FileManager.default.removeItem(at: file)
            defer { try? FileManager.default.removeItem(at: file) }
            try await Self.fetch(CohereModel.wordTimes, from: model.baseURL, to: file)
            let place = model.folder.appendingPathComponent(CohereModel.wordTimes.name)
            try? FileManager.default.removeItem(at: place)
            try FileManager.default.moveItem(at: file, to: place)
        }
        if !SpeakerModel.files.installed { try await install(SpeakerModel.files, progress: progress) }
    }

    public func removeSpeakers() throws {
        guard !installing else { throw CohereAssetError.busy }
        guard FileManager.default.fileExists(atPath: SpeakerModel.files.folder.path) else { return }
        try FileManager.default.removeItem(at: SpeakerModel.files.folder)
    }

    private static func fetch(_ asset: CohereAsset, from base: URL, to file: URL,
                              progress: (@Sendable (Double) -> Void)? = nil) async throws {
        let config = URLSessionConfiguration.ephemeral
        config.allowsCellularAccess = false
        config.allowsExpensiveNetworkAccess = false
        config.timeoutIntervalForResource = 3_600
        try Task.checkCancellation()
        let transfer = ModelTransfer(file: file, size: asset.bytes, progress: progress)
        try await transfer.fetch(base.appendingPathComponent(asset.remote + asset.name), configuration: config)
        try Task.checkCancellation()
        try asset.verify(file)
    }

    private func install(_ model: ModelFiles, progress: @escaping @Sendable (Double) -> Void) async throws {
        let fm = FileManager.default
        var root = model.folder.deletingLastPathComponent()
        try fm.createDirectory(at: root, withIntermediateDirectories: true)
        var attributes = URLResourceValues()
        attributes.isExcludedFromBackup = true
        try root.setResourceValues(attributes)
        // Remove this store's unfinished staging area after a terminated download.
        let staging = root.appendingPathComponent(".incoming", isDirectory: true)
        if fm.fileExists(atPath: staging.path) { try fm.removeItem(at: staging) }
        let space = try root.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey, .volumeAvailableCapacityKey])
        guard model.fits(important: space.volumeAvailableCapacityForImportantUsage,
                         filesystem: space.volumeAvailableCapacity.map(Int64.init)) else {
            throw CohereAssetError.insufficientSpace
        }
        try fm.createDirectory(at: staging, withIntermediateDirectories: false)
        defer { try? fm.removeItem(at: staging) }

        let largest = model.assets.max { $0.bytes < $1.bytes }?.name
        for asset in model.assets {
            let file = staging.appendingPathComponent(asset.name)
            try fm.createDirectory(at: file.deletingLastPathComponent(), withIntermediateDirectories: true)
            try await Self.fetch(asset, from: model.baseURL, to: file,
                                 progress: asset.name == largest ? progress : nil)
        }
        try Task.checkCancellation()
        if fm.fileExists(atPath: model.folder.path) {
            _ = try fm.replaceItemAt(model.folder, withItemAt: staging)
        } else {
            try fm.moveItem(at: staging, to: model.folder)
        }
    }

    public func remove(_ model: CohereModel) async throws {
        guard !installing else { throw CohereAssetError.busy }
        installing = true
        defer { installing = false }
        await CohereDecoder.shared.unload()
        guard FileManager.default.fileExists(atPath: model.folder.path) else { return }
        try FileManager.default.removeItem(at: model.folder)
    }
}

private final class ModelTransfer: NSObject, URLSessionDownloadDelegate, Sendable {
    let file: URL
    let size: Int
    let progress: (@Sendable (Double) -> Void)?
    private let pending = Mutex<CheckedContinuation<Void, Error>?>(nil)

    init(file: URL, size: Int, progress: (@Sendable (Double) -> Void)?) {
        self.file = file
        self.size = size
        self.progress = progress
    }

    // The async convenience download can bypass didWriteData. Use a delegate
    // task so progress, cancellation and the size limit cover every transfer.
    func fetch(_ url: URL, configuration: URLSessionConfiguration) async throws {
        let session = URLSession(configuration: configuration, delegate: self, delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        let task = session.downloadTask(with: url)
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { continuation in
                pending.withLock { $0 = continuation }
                if Task.isCancelled {
                    complete(.failure(CancellationError()))
                } else {
                    task.resume()
                }
            }
        } onCancel: {
            task.cancel()
        }
    }

    private func complete(_ result: Result<Void, Error>) {
        let waiter = pending.withLock { value in
            defer { value = nil }
            return value
        }
        waiter?.resume(with: result)
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        // On success didFinishDownloadingTo has already moved the temporary file.
        complete(.failure(error ?? CohereAssetError.invalidFile))
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping @Sendable (URLRequest?) -> Void) {
        completionHandler(request.url?.scheme == "https" ? request : nil)
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                    didFinishDownloadingTo location: URL) {
        guard (downloadTask.response as? HTTPURLResponse)?.statusCode == 200 else {
            complete(.failure(URLError(.badServerResponse)))
            return
        }
        do {
            try FileManager.default.moveItem(at: location, to: file)
            complete(.success(()))
        } catch { complete(.failure(error)) }
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask,
                    didWriteData bytesWritten: Int64, totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64) {
        guard totalBytesWritten <= size else {
            downloadTask.cancel()
            return
        }
        // Do not refresh the settings form for every network packet.
        let step = max(1, Int64(size / 200))
        if totalBytesWritten == size || (totalBytesWritten - bytesWritten) / step != totalBytesWritten / step {
            progress?(Double(totalBytesWritten) / Double(size))
        }
    }
}
