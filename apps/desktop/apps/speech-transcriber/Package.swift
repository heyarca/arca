// swift-tools-version: 6.2
// TranscriberCore holds what can be tested without a model or a GPU.
import PackageDescription

let package = Package(
    name: "ArcaSpeechTranscriber",
    platforms: [.macOS(.v15)],
    products: [.executable(name: "arca-speech-transcriber", targets: ["ArcaSpeechTranscriber"])],
    dependencies: [
        .package(url: "https://github.com/BradleyFarquharson/cohere-metal.git",
                 revision: "0a2e85f3abf74b46d0f82753abc59349310830d7"),
    ],
    targets: [
        .target(name: "TranscriberCore"),
        .executableTarget(name: "ArcaSpeechTranscriber", dependencies: [
            "TranscriberCore",
            .product(name: "CohereMetal", package: "cohere-metal"),
        ]),
        .testTarget(name: "TranscriberCoreTests", dependencies: ["TranscriberCore"]),
    ]
)
