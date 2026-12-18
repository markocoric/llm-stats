// swift-tools-version: 5.9
import PackageDescription

let package = Package(
    name: "LLMStatsMenuBar",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .executable(name: "LLMStatsMenuBar", targets: ["LLMStatsMenuBar"])
    ],
    targets: [
        .executableTarget(
            name: "LLMStatsMenuBar",
            path: "Sources/LLMStatsMenuBar",
            resources: [
                .copy("Resources/Icons")
            ]
        ),
        .testTarget(
            name: "LLMStatsMenuBarTests",
            dependencies: ["LLMStatsMenuBar"],
            path: "Tests/LLMStatsMenuBarTests"
        ),
    ]
)
