// swift-tools-version: 6.0
import PackageDescription

// Apple's on-device speech recognition, shared by the iPhone app (apps/ios/Kit) and the Mac app's speech helper
// (apps/desktop/native/speech-macos). `SpeechAnalyzer` needs macOS 26, so what uses it says so; the rest runs from
// macOS 14, where the helper brings its own recognizer.
let package = Package(
    name: "CodyncSpeech",
    platforms: [.iOS("26.0"), .macOS(.v14)],
    products: [.library(name: "CodyncSpeech", targets: ["CodyncSpeech"])],
    targets: [
        .target(name: "CodyncSpeech", path: "Sources"),
        .testTarget(name: "CodyncSpeechTests", dependencies: ["CodyncSpeech"], path: "Tests"),
    ]
)
