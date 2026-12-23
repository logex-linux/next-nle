// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "NextNLEStudio",
    platforms: [
        .macOS(.v14)
    ],
    products: [
        .library(name: "NLECoreClient", targets: ["NLECoreClient"]),
        .library(name: "AutoChoreoKit", targets: ["AutoChoreoKit"]),
        .library(name: "TranscriptCutKit", targets: ["TranscriptCutKit"]),
        .library(name: "DirectorKit", targets: ["DirectorKit"]),
        .executable(name: "StudioApp", targets: ["StudioApp"])
    ],
    targets: [
        .target(
            name: "NLECoreClient",
            path: "Sources/NLECoreClient"
        ),
        .target(
            name: "AutoChoreoKit",
            dependencies: ["NLECoreClient"],
            path: "Sources/AutoChoreoKit"
        ),
        .target(
            name: "TranscriptCutKit",
            dependencies: ["NLECoreClient"],
            path: "Sources/TranscriptCutKit"
        ),
        .target(
            name: "DirectorKit",
            dependencies: ["NLECoreClient"],
            path: "Sources/DirectorKit"
        ),
        .executableTarget(
            name: "StudioApp",
            dependencies: [
                "NLECoreClient",
                "AutoChoreoKit",
                "TranscriptCutKit",
                "DirectorKit"
            ],
            path: "Sources/StudioApp"
        ),
        .testTarget(
            name: "NLECoreClientTests",
            dependencies: ["NLECoreClient"],
            path: "Tests/NLECoreClientTests"
        ),
        .testTarget(
            name: "AutoChoreoKitTests",
            dependencies: ["AutoChoreoKit", "NLECoreClient"],
            path: "Tests/AutoChoreoKitTests"
        ),
        .testTarget(
            name: "TranscriptCutKitTests",
            dependencies: ["TranscriptCutKit", "NLECoreClient"],
            path: "Tests/TranscriptCutKitTests"
        ),
        .testTarget(
            name: "DirectorKitTests",
            dependencies: ["DirectorKit", "NLECoreClient"],
            path: "Tests/DirectorKitTests"
        ),
        .testTarget(
            name: "StudioAppTests",
            dependencies: [
                "StudioApp",
                "NLECoreClient",
                "AutoChoreoKit",
                "TranscriptCutKit",
                "DirectorKit"
            ],
            path: "Tests/StudioAppTests"
        ),
        .testTarget(
            name: "ComplianceTests",
            dependencies: [],
            path: "Tests/ComplianceTests"
        )
    ],
    swiftLanguageModes: [.v6]
)
