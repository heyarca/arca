// swift-tools-version: 5.10
// Arca in the Mac notch: a small AppKit helper the Electron shell launches and stops.
// NotchCore holds everything that can be tested without a screen (daemon JSON to mood,
// the stdin/stdout protocol, notch geometry); ArcaNotch is the panel itself.
import PackageDescription

let package = Package(
    name: "arca-notch",
    platforms: [.macOS(.v14)],
    products: [.executable(name: "arca-notch", targets: ["ArcaNotch"])],
    targets: [
        .target(name: "NotchCore"),
        .executableTarget(name: "ArcaNotch", dependencies: ["NotchCore"]),
        .testTarget(name: "NotchCoreTests", dependencies: ["NotchCore", "ArcaNotch"]),
    ]
)
