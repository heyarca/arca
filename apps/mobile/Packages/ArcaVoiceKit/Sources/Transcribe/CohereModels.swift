import ArcaVoiceCore
import CryptoKit
import Foundation
import Synchronization

/// What writes down the words on this device.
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

    /// What to use when nobody has picked one.
    public static func best(of installed: Set<CohereModel>) -> Self {
        installed.contains(.full) ? .full : installed.contains(.nano) ? .nano : .apple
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
    var files: ModelFiles {
        ModelFiles(folder: folder, baseURL: baseURL, assets: assets + (self == .full ? [Self.wordTimes] : []))
    }

    /// What the large model's word times need. A download without it still
    /// transcribes, so its absence doesn't make an earlier one count as missing.
    static let wordTimes = CohereAsset(name: "alignment.json", bytes: 599_106,
                                       sha256: "8d9588869cf05c4244e33fd797fafb38677d30ff9fc18f27f50a805d228551f3")

    static func timesWords(in folder: URL) -> Bool { wordTimes.isIn(folder) }

    /// Whether an installed model can say when each word was spoken.
    var timesWords: Bool { self == .nano || Self.timesWords(in: folder) }

    var revision: String {
        switch self {
        case .nano: "e7abe35295a4d6e7cea3d8c81655f7223f10b31f"
        case .full: "28653b354d35fb964ddb6d894d9990d6422f0dc0"
        }
    }

    var baseURL: URL {
        let repository = self == .nano
            ? "FluidInference/cohere-transcribe-2.0-nano-coreml" : "Muesli-HQ/cohere-transcribe-2.0-metal-q8q4"
        let prefix = self == .nano ? "q8/" : ""
        return URL(string: "https://huggingface.co/\(repository)/resolve/\(revision)/\(prefix)")!
    }

    var assets: [CohereAsset] { self == .nano ? Self.nanoAssets : Self.fullAssets }

    private static let fullAssets = [
        CohereAsset(name: "index.json", bytes: 181_231,
                    sha256: "2d61820cee343bec6c8cc7f587ccc87dd4fb8d1ba2fa9dd4dc4095bdf3ce2838"),
        CohereAsset(name: "vocab.json", bytes: 170_589,
                    sha256: "71fdbd5e26b07d5310d59ab46e3dda6e2bc9f143e9ed21a4c47b14ab1604517e"),
        CohereAsset(name: "weights.bin", bytes: CohereModel.full.weightsSize,
                    sha256: "86679bb806e381f26bdfd236b4a13e85e1845bccf8cea9a63557d2a0a9503a36"),
    ]

    /// The fourth decoder: on an iPhone 12 mini the fifth takes 60% longer.
    private static let nanoAssets = [
        CohereAsset(name: "alignment_tokenizer.json", bytes: 1_639_617,
                    sha256: "f8cc0473d6eddf38289a2084c3a12bbf211911ff95819fe5f3ee43c113bb1587"),
        CohereAsset(name: "vocab.json", bytes: 322_131,
                    sha256: "43439bf10b6818ed8df748a119abd0c8bd8d4d783baf5fa470d3a16903311076"),
        CohereAsset(name: "cohere_alignment_head.mlmodelc/analytics/coremldata.bin", bytes: 243,
                    sha256: "80194757ad5bf93ade57a102ee9c1dd9af4537eb0d7090d47fcd88b0c2100f4f"),
        CohereAsset(name: "cohere_alignment_head.mlmodelc/coremldata.bin", bytes: 738,
                    sha256: "3477c0b78200a83872070a506e9dd0ab75118866750d23a3dccd5e35e4960abe"),
        CohereAsset(name: "cohere_alignment_head.mlmodelc/model.mil", bytes: 55_308,
                    sha256: "7574ddbac4741b9bcd635998a5f2f1111e0d191db3e5e971de5c6fc900e54561"),
        CohereAsset(name: "cohere_alignment_head.mlmodelc/weights/weight.bin", bytes: 53_796_416,
                    sha256: "f7d7d7f7b0554a406c1955d85b8a018df8e9460b08c18aae1d60f19a93540f2e"),
        CohereAsset(name: "cohere_decoder_cache_external_v4.mlmodelc/analytics/coremldata.bin", bytes: 243,
                    sha256: "a41164899ccfa5303fe62d87796f4bf5df43bb415d72abc46f7b88c8b9d0cb08"),
        CohereAsset(name: "cohere_decoder_cache_external_v4.mlmodelc/coremldata.bin", bytes: 1_127,
                    sha256: "00c43be36ed504cc3a3b32c1e7b16e8ed41c9d8e55fdcf4a16f7def5a191cbba"),
        CohereAsset(name: "cohere_decoder_cache_external_v4.mlmodelc/model.mil", bytes: 193_766,
                    sha256: "e01bc229146924fb5a8f5aa72f104dfd263ebe360189cc4a99815296ce29d386"),
        CohereAsset(name: "cohere_decoder_cache_external_v4.mlmodelc/weights/weight.bin", bytes: 167_981_120,
                    sha256: "466109cd7329c4c821a9dcd6fe100280aa07a64c7f2882a40788243d6403417f"),
        CohereAsset(name: "cohere_encoder_v3.mlmodelc/analytics/coremldata.bin", bytes: 243,
                    sha256: "c467108ec9242bedfdc18019cd433fd7af1aeaeee579b1ca7282f7cb78cc0287"),
        CohereAsset(name: "cohere_encoder_v3.mlmodelc/coremldata.bin", bytes: 758,
                    sha256: "a8a91233101c67e7cf5b20651960075b78cb84ddfefe5ddcbf2ff364c1505192"),
        CohereAsset(name: "cohere_encoder_v3.mlmodelc/model.mil", bytes: 1_276_775,
                    sha256: "f3e39a468d1056b3aaab655dc1d4a56fc51052c50f5ca75c647e4e72e7b1461a"),
        CohereAsset(name: "cohere_encoder_v3.mlmodelc/weights/weight.bin", bytes: 359_977_728,
                    sha256: "6c7432dab450c7ada136c3b7efaceaac68cbddfba32c0cf664b07e79c8229475"),
    ]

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
        // The first start translates the model for this phone's Neural Engine.
        // Better now than when a recording waits for it.
        if model == .nano { try? await NanoDecoder.shared.prepare(from: model.folder) }
    }

    /// The speaker model, and the word times that a Cohere model from an
    /// earlier download lacks.
    public func installSpeakers(progress: @escaping @Sendable (Double) -> Void) async throws {
        guard !installing else { throw CohereAssetError.busy }
        installing = true
        defer { installing = false }
        for model in CohereModel.allCases where model.installed && !model.timesWords {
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
        await NanoDecoder.shared.unload()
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
