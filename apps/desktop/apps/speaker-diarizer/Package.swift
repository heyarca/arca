// swift-tools-version: 6.2
import PackageDescription

let package = Package(
    name: "ArcaSpeakerDiarizer",
    platforms: [.macOS(.v15)],
    products: [.executable(name: "arca-speaker-diarizer", targets: ["ArcaSpeakerDiarizer"])],
    dependencies: [
        .package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.3", traits: ["Diarizer"]),
    ],
    targets: [
        .target(name: "SpeakerTurns", dependencies: [
            .product(name: "FluidAudio", package: "FluidAudio"),
        ]),
        .executableTarget(name: "ArcaSpeakerDiarizer", dependencies: [
            "SpeakerTurns",
            .product(name: "FluidAudio", package: "FluidAudio"),
        ]),
        .testTarget(name: "ArcaSpeakerDiarizerTests", dependencies: ["SpeakerTurns"]),
    ]
)
