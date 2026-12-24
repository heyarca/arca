// swift-tools-version:6.1
import PackageDescription

let package = Package(
    name: "ArcaVoiceKit",
    platforms: [
        .macOS("15.0"),
        .iOS("26.0"),
    ],
    products: [
        .library(name: "ArcaVoiceKit", targets: ["ArcaVoiceKit"]),
    ],
    dependencies: [
        // On-device speaker separation, voice prints and Cohere Nano (Core ML).
        // The trait list keeps its TTS and text-normalization binaries out of
        // the build.
        .package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.8",
                 traits: ["Diarizer"]),
    ],
    targets: [
        .target(name: "ArcaVoiceCore"),
        .target(name: "Capture", dependencies: ["ArcaVoiceCore"]),
        // ARCA↔ARCA calling: our own audio path, so calls can be recorded with
        // headphones on and without a notification tone. See docs/calling.md.
        .target(name: "Calling", dependencies: ["ArcaVoiceCore"]),
        // Xcode compiles .metal files even under .copy. The runtime needs
        // the original shader text for Metal 4 specialization on the device.
        .target(name: "CohereMetal", path: "Vendor/CohereMetal",
                resources: [.copy("Kernels.metal.txt"), .copy("Alignment.metal.txt"), .copy("LICENSE.txt")],
                swiftSettings: [.swiftLanguageMode(.v5)]),
        .target(name: "Transcribe", dependencies: ["ArcaVoiceCore", "CohereMetal",
                                                   .product(name: "FluidAudio", package: "FluidAudio")],
                resources: [.copy("PrivacyInfo.xcprivacy")]),
        .target(name: "Diarize", dependencies: ["ArcaVoiceCore",
                                                .product(name: "FluidAudio", package: "FluidAudio")]),
        .target(name: "Store", dependencies: ["ArcaVoiceCore"]),
        // Body + focus domain: pure scoring and profiling, no HealthKit, so it
        // compiles and unit-tests on the Mac where HealthKit doesn't exist.
        .target(name: "Vitals", dependencies: ["ArcaVoiceCore"]),
        .target(name: "Intelligence", dependencies: ["ArcaVoiceCore", "Store", "Vitals", "Transcribe"]),
        .target(
            name: "ArcaVoiceKit",
            dependencies: ["ArcaVoiceCore", "Capture", "Calling", "Transcribe", "Diarize", "Intelligence", "Store", "Vitals"]
        ),
        // Modules are listed directly so tests can reach their internals with
        // `@testable import` — the re-export through ArcaVoiceKit only carries
        // the public surface.
        .testTarget(name: "ArcaVoiceKitTests",
                    dependencies: ["ArcaVoiceKit", "ArcaVoiceCore", "Vitals", "Calling", "Intelligence",
                                   "Capture", "Transcribe", "Store", "Diarize"],
                    resources: [.copy("Fixtures/NotesShare"), .copy("Fixtures/memory-page.json")]),
    ]
)
