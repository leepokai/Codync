import Foundation

/// Phone/host compatibility: each side names the oldest version of the other it still works
/// with (docs/reference/compatibility.md). The host sends `minApp` in `hello`; this app keeps
/// `minHost`. Mirrors `host/src/compat.rs`.
public enum VersionMismatch: Equatable, Sendable {
    /// This app is older than the host's `minApp`.
    case updateApp(minimum: String)
    /// The host is older than `minHost`; `version` is nil when it refused this app's handshake without naming one.
    case updateHost(version: String?, minimum: String)
    /// The Codync cloud's emergency floor turned this app version away (`AppFloor`); `reason` says why.
    case appFloor(reason: String)

    /// This app is the side to update.
    public var isForApp: Bool {
        switch self {
        case .updateApp, .appFloor: true
        case .updateHost: false
        }
    }

    /// The oldest host this app works with. Raise it only when the app starts depending on
    /// something older hosts don't have (an optional feature hides its control instead).
    /// 2.58.1: the channel is X-Wing only (docs/reference/remote-relay.md).
    public static let minHost = "2.58.1"

    /// Checks this app (`app`) against a host's version and `minApp` (nil from hosts that predate it).
    public static func check(app: String, minHost: String = minHost, hostVersion: String, minApp: String?) -> VersionMismatch? {
        if let minApp, AppVersion.isBelow(app, minApp) { return .updateApp(minimum: minApp) }
        if AppVersion.isBelow(hostVersion, minHost) { return .updateHost(version: hostVersion, minimum: minHost) }
        return nil
    }

    /// A host refused this app's handshake (`reject unsupportedVersion` or close 4400). One since 2.58.1 names its
    /// `version` and `minApp`, and is newer than this app understands: this app updates, to `minApp` when it's
    /// below that, else to the host's version. An older one names neither, and is too old for this app.
    public static func refused(app: String, minHost: String = minHost, hostVersion: String?, minApp: String?) -> VersionMismatch {
        guard let hostVersion else { return .updateHost(version: nil, minimum: minHost) }
        if let minApp, AppVersion.isBelow(app, minApp) { return .updateApp(minimum: minApp) }
        return .updateApp(minimum: hostVersion)
    }
}

/// The two fields a compatibility check needs, readable even from a `hello` whose other
/// fields this app version can't decode.
public struct HostVersion: Codable, Equatable, Sendable {
    public var version: String
    public var minApp: String?

    public init(version: String, minApp: String? = nil) {
        self.version = version
        self.minApp = minApp
    }
}

public enum AppVersion {
    /// This build's marketing version ("" when the bundle has none, e.g. in tests: never blocks).
    public static let current = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""

    /// `major.minor.patch`, ignoring a leading `v` and any pre-release or build suffix; missing
    /// parts count as 0. `nil` for anything else.
    public static func parse(_ version: String) -> [Int]? {
        var core = Substring(version.trimmingCharacters(in: .whitespaces))
        if core.first == "v" { core = core.dropFirst() }
        guard let numbers = core.split(separator: "-", maxSplits: 1, omittingEmptySubsequences: false).first?
            .split(separator: "+", maxSplits: 1, omittingEmptySubsequences: false).first else { return nil }
        let parts = numbers.split(separator: ".", omittingEmptySubsequences: false)
        guard (1...3).contains(parts.count) else { return nil }
        var result: [Int] = []
        for part in parts {
            guard !part.isEmpty, part.allSatisfy(\.isASCII), part.allSatisfy(\.isNumber), let n = Int(part) else { return nil }
            result.append(n)
        }
        return result + Array(repeating: 0, count: 3 - result.count)
    }

    /// Whether `version` is below `minimum`; an unreadable version never is.
    public static func isBelow(_ version: String, _ minimum: String) -> Bool {
        guard let v = parse(version), let m = parse(minimum) else { return false }
        return v.lexicographicallyPrecedes(m)
    }
}

/// The iPhone app in the App Store (iTunes lookup API).
public enum AppStoreRelease {
    public static let appID = "6760984418"
    public static let page = URL(string: "https://apps.apple.com/app/id\(appID)")!

    public static let reviewPage = URL(string: "https://apps.apple.com/app/id\(appID)?action=write-review")!

    /// The version live in the App Store; nil when the lookup has no result.
    public static func latestVersion(session: URLSession = .shared) async throws -> String? {
        struct Lookup: Decodable {
            struct Result: Decodable { var version: String? }
            var results: [Result]
        }
        // Apple's CDN keeps the bare URL for up to a day after a release; a query string of its own skips it.
        let url = URL(string: "https://itunes.apple.com/lookup?id=\(appID)&_=\(Int(Date.now.timeIntervalSince1970))")!
        var request = URLRequest(url: url)
        request.timeoutInterval = 10
        request.cachePolicy = .reloadIgnoringLocalCacheData
        let (data, response) = try await session.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw URLError(.badServerResponse) }
        return try JSONDecoder().decode(Lookup.self, from: data).results.first?.version
    }
}

/// Newer releases worth a (dismissible) reminder while everything still works together.
public enum UpdateReminder {
    /// The App Store has a newer app than this one, and it wasn't dismissed.
    public static func app(current: String, store: String?, dismissed: String?) -> String? {
        guard let store, AppVersion.isBelow(current, store), store != dismissed else { return nil }
        return store
    }
}
