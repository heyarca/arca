import Foundation

/// NVIDIA's Nemotron 3 Diarization as FluidAudio converted it for the Neural
/// Engine. Tells up to eight voices apart. See `NemotronVoiceDiarizer`.
public enum SpeakerModel {
    private static let revision = "25a90f97f254428d4b30374b76af9c74fdee8327"
    private static let bundle = "Nemotron3Diarizer_c128_split_w8a8.mlmodelc"

    static let files = ModelFiles(
        folder: URL.applicationSupportDirectory.appending(path: "SpeechModels/speakers-\(revision)",
                                                          directoryHint: .isDirectory),
        baseURL: URL(string: "https://huggingface.co/FluidInference/nemotron-3-diarization-coreml/resolve/\(revision)/")!,
        assets: [
            CohereAsset(name: "learnable_sil_emb.bin", bytes: 2_048,
                        sha256: "d4417b3c0eabdf7c47032fac2b5b5a7ee83d819a6ddda8fd8eaf74e2b5cc4ac7"),
            CohereAsset(name: "pre_encode_proj_t.bin", bytes: 2_097_152,
                        sha256: "eb15b89e7af9813331a7d8db02e83e30bf97463d272c748e72086bafd4e81c60"),
            CohereAsset(name: "\(bundle)/analytics/coremldata.bin", remote: "split/", bytes: 243,
                        sha256: "9522ac23edf90deb9bc4d3ef97ca435a90df499d346c4806351784b5a8decb60"),
            CohereAsset(name: "\(bundle)/coremldata.bin", remote: "split/", bytes: 605,
                        sha256: "777c6c6240baef5973b99b6984e9bb3a1f6a4812de28d3c65317be8911491421"),
            CohereAsset(name: "\(bundle)/model.mil", remote: "split/", bytes: 759_134,
                        sha256: "fdc429dae043fd0e10c9c91408a6002df6b90c71ef5c30877c56f7796abb6c53"),
            CohereAsset(name: "\(bundle)/weights/weight.bin", remote: "split/", bytes: 99_249_792,
                        sha256: "9a4c5de6ba011560713206b76c357d99ee596d1f1a58c66368b82834f9e12f95"),
        ])

    /// Nil until every file is there.
    public static var installedFolder: URL? { files.installed ? files.folder : nil }

    /// Whether lines two people share can be split as well: that takes word
    /// times, and a Cohere model downloaded before the app used them has none.
    public static var installed: Bool {
        files.installed && CohereModel.allCases.allSatisfy { !$0.installed || CohereModel.timesWords(in: $0.folder) }
    }
}
