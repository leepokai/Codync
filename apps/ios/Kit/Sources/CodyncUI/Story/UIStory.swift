#if DEBUG
import CodyncKit
import Foundation

/// The made-up computers the app's pictures are taken of (docs/guides/ui-screenshots.md): what each one's host says
/// and answers, read from the file `CODYNC_UI_STORY` names (docs/reference/fixtures/ui-story.json). Everything after
/// that is the app itself: its decoders, stores and screens. Only in debug builds.
public struct UIStory: Decodable, Sendable {
    /// This run's story; nil in every other run.
    public static let current = ProcessInfo.processInfo.environment["CODYNC_UI_STORY"].map(UIStory.init(path:))
    /// Where the pictures and what went wrong with them go, for the UI test that asked for them.
    private static let folder = ProcessInfo.processInfo.environment["CODYNC_UI_STORY_PICTURES"].map { URL(filePath: $0) }

    /// Whose phone the app opens on.
    enum Phone {
        /// One that has paired the story's computers, without an account.
        case paired
        /// One that never had the app.
        case new
    }
    @MainActor static var phone = Phone.paired

    let computers: [StoryComputer]

    private init(path: String) {
        do {
            let told = try JSONDecoder().decode(Self.self, from: Data(contentsOf: URL(filePath: path)))
            computers = LongWords.current.map { words in told.computers.map { $0.said(in: words) } } ?? told.computers
        } catch {
            fatalError("Can't read the UI story \(path): \(error)") // interface-text-ok: only a screenshot run has one
        }
    }

    /// Has the app do what the UI test that takes its pictures asks (`StoryCamera`). `reopen` brings it back to how it
    /// opens, on new `accounts()`.
    @MainActor
    public static func takePictures(reopen: @escaping @MainActor () -> AccountStore) {
        if current != nil, let folder { StoryCamera.listen(folder: folder, reopen: reopen) }
    }

    /// What the phone has: whatever this one had is gone, no setting was ever changed, and nothing is asked of the
    /// network.
    @MainActor
    public func accounts() -> AccountStore {
        URLProtocol.registerClass(StoryOffline.self)
        let settings = UserDefaults.standard
        if let app = Bundle.main.bundleIdentifier { settings.removePersistentDomain(forName: app) }
        for done in ["onboardingCompleted", "withoutAccount"] { settings.set(Self.phone == .paired, forKey: done) }
        let storage = SharedStore.Context(accountID: nil, suite: "com.pokai.Codync.ui-story")
        storage.erase()
        let paired = Self.phone == .paired ? computers.enumerated().map { $1.paired(number: $0 + 1) } : []
        let hosts = Dictionary(uniqueKeysWithValues: zip(paired, computers))
        storage.computers = paired
        return AccountStore(storage: storage, cloud: nil) { computer in
            BotStore(computer: computer, storage: storage) { _ in
                guard let host = hosts[computer] else { throw HostError.unreachable }
                return StoryTransport(computer: host)
            }
        }
    }
}

extension UIStory {
    /// Tells the UI test why its pictures are worth nothing: it fails with these lines.
    @MainActor
    static func report(_ problem: String) {
        guard let file = folder?.appending(path: "problems.txt") else { fatalError(problem) }
        do {
            let said = (try? String(contentsOf: file, encoding: .utf8)) ?? ""
            if !said.contains(problem) { try (said + problem + "\n").write(to: file, atomically: true, encoding: .utf8) }
        } catch {
            fatalError("\(problem) (not written to \(file.path()): \(error))")
        }
    }
}

/// One computer of the story, in its host's own JSON.
struct StoryComputer: Decodable, Sendable {
    struct Answer: Decodable, Sendable {
        let method: String
        /// What was asked. The app may say more with it (how many entries, which page).
        let body: [String: JSONValue]
        let result: JSONValue
    }

    let hello: JSONValue
    /// Its events stream from the start.
    let events: [JSONValue]
    let answers: [Answer]

    /// All it says, in long words.
    func said(in words: LongWords) -> Self {
        Self(hello: words.lengthen(hello), events: events.map { words.lengthen($0) },
             answers: answers.map { Answer(method: $0.method, body: $0.body, result: words.lengthen($0.result)) })
    }

    /// It as this phone would have paired it, with a key that is only its number in the story.
    func paired(number: Int) -> Computer {
        let key = Data(repeating: UInt8(number), count: 32)
        return Computer(id: RelayCrypto.computerId(signKey: key), name: hello["name"]?.string ?? "",
                        signKey: key.base64EncodedString().replacingOccurrences(of: "=", with: ""), device: hello["device"]?.string)
    }

    /// Calls that only tell the computer something, and those that have it do something: nothing comes of either.
    private static let told: Set<String> = ["markRead", "refreshBackends", "refreshThreadPr", "registerDevice", "unregisterDevice"]

    func answer(_ method: String, _ body: [String: JSONValue]) -> JSONValue? {
        if method == "hello" { return hello }
        let body = LongWords.current.map { body.mapValues($0.shorten) } ?? body
        let answer = answers.first { answer in answer.method == method && answer.body.allSatisfy { body[$0.key] == $0.value } }
        return answer?.result ?? (Self.told.contains(method) ? .object([:]) : nil)
    }
}

private extension JSONValue {
    subscript(key: String) -> JSONValue? {
        if case let .object(values) = self { values[key] } else { nil }
    }
}
#endif
