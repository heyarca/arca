// swift-tools-version:6.1
import PackageDescription

// Standalone checks for the Today screen's rules. The source is the app's own
// file (symlinked), so the tests exercise exactly what ships.
let package = Package(
    name: "TodayChecks",
    platforms: [.macOS("15.0")],
    targets: [
        .target(name: "TodayCore"),
        .testTarget(name: "TodayCoreTests", dependencies: ["TodayCore"]),
    ]
)
