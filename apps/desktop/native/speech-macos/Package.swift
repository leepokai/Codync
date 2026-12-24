// swift-tools-version: 6.0
import PackageDescription

// codync-speech: on-device speech for the Mac app's dictation and calls. Apple's recognizers since macOS 26 come from the
// package the iPhone app shares (apps/speech-apple); the one before them, SFSpeechRecognizer, is only here.
let package = Package(
    name: "codync-speech",
    platforms: [.macOS(.v14)],
    dependencies: [.package(path: "../../../speech-apple")],
    targets: [
        .executableTarget(name: "codync-speech", dependencies: [.product(name: "CodyncSpeech", package: "speech-apple")], path: "Sources"),
        .testTarget(name: "SpeechHelperTests", dependencies: ["codync-speech"], path: "Tests"),
    ]
)
