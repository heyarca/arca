// swift-tools-version: 5.9
import PackageDescription
let package = Package(name: "MarkdownSpike", platforms: [.macOS(.v14)], targets: [.testTarget(name: "FixtureTests", path: "Tests")])
