// swift-tools-version: 6.2
import PackageDescription
let package = Package(name: "ArcaMaxKit", platforms: [.macOS(.v15), .iOS(.v26)],
  products: [.library(name: "ArcaMaxKit", targets: ["ArcaMaxKit"])],
  targets: [.target(name: "ArcaMaxKit"), .testTarget(name: "ArcaMaxKitTests", dependencies: ["ArcaMaxKit"])])
