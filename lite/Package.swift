// swift-tools-version: 6.0
import PackageDescription

// The rules (LiteCore) use nothing but Foundation, so CI tests them on Linux. The app needs macOS.
let package = Package(
    name: "assist-lite",
    platforms: [.macOS(.v14)],
    targets: [
        .target(name: "LiteCore"),
        .testTarget(name: "LiteCoreTests", dependencies: ["LiteCore"]),
    ]
)

#if os(macOS)
package.targets.append(
    .executableTarget(
        name: "assist-lite",
        dependencies: ["LiteCore"],
        path: "Sources/AssistLite",
        linkerSettings: [.linkedFramework("Carbon")]
    ))
#endif
