// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "CodyncKit",
    platforms: [.iOS("26.0")],
    products: [
        .library(name: "CodyncKit", targets: ["CodyncKit"]),
        .library(name: "CodyncUI", targets: ["CodyncUI"]),
    ],
    dependencies: [
        // libwebrtc for the remote screen viewer (hardware H.264 over WebRTC) and realtime voice calls.
        .package(url: "https://github.com/stasel/WebRTC.git", exact: "159.0.0"),
        // Terminal emulator for agent install and sign-in. Its build-tool plugin
        // (SwiftTermBuildInfoPlugin: reads its own checkout's git state and terminfo
        // file, writes two Swift files, no network) runs at the commit we reviewed only
        // (tools/swift-plugins.json): docs/guides/dependency-updates.md#package-plugins.
        .package(url: "https://github.com/migueldeicaza/SwiftTerm.git", exact: "1.99.6"),
        // On-device speech recognition, shared with the Mac app's speech helper.
        .package(path: "../../speech-apple"),
    ],
    targets: [
        .target(name: "CodyncKit", resources: [
            .copy("Resources/Languages/zh-Hans.json"),
            .copy("Resources/Languages/zh-Hant.json"),
            .copy("Resources/Languages/ja.json"),
            .copy("Resources/Languages/ko.json"),
            .copy("Resources/Languages/fr.json"),
            .copy("Resources/Languages/de.json"),
            .copy("Resources/Languages/es.json"),
            .copy("Resources/Languages/pt-BR.json"),
            .copy("Resources/Languages/ru.json"),
            .copy("Resources/Languages/it.json"),
            .process("Resources/ProviderIcons.xcassets"),
        ]),
        .target(
            name: "CodyncUI",
            dependencies: [
                "CodyncKit",
                .product(name: "WebRTC", package: "WebRTC"),
                .product(name: "SwiftTerm", package: "SwiftTerm"),
                .product(name: "CodyncSpeech", package: "speech-apple"),
            ],
            resources: [.process("Resources/AgentIcons.xcassets"), .process("Resources/PullIcons.xcassets"), .copy("Resources/Announcements"), .copy("Resources/ArtifactPage")]
        ),
        .testTarget(name: "CodyncKitTests", dependencies: ["CodyncKit"], resources: [.copy("Fixtures"), .process("group-home.json"), .process("remote-relay-vectors.json")]),
        .testTarget(name: "CodyncUITests", dependencies: ["CodyncUI", "CodyncKit", .product(name: "CodyncSpeech", package: "speech-apple")], resources: [.process("artifact-pages.json"), .process("bare-links.json")]),
    ]
)
