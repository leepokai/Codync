import CryptoKit
import Foundation
import os

public struct SavedThreadEditProof: Codable, Equatable, Sendable {
    public let source: ThreadDraftRecall
    public var repaired: [String: String]?
    public var removed: [String: String] = [:]

    public init(source: ThreadDraftRecall) { self.source = source }
}

private let log = Logger(subsystem: "com.pokai.Codync", category: "Account")

/// Values shared between the app, its widgets and its notification extension through the App Group,
/// one namespace per account context so a signed-out account's data never shows in another.
public enum SharedStore {
    public static let appGroup = AppEnvironment.current.appGroup
    /// The APNs push relay (relay/ in this repo).
    public static let relayURL = "https://push.codync.dev"

    package static let recalledThreadSendPrefix = "/recalled-thread-send/"
    package static let movedThreadRecallPrefix = recalledThreadSendPrefix + "moved-recall/"

    /// The App Group's shared defaults, read by the app, its widgets and its notification extension alike.
    public static var defaults: UserDefaults { UserDefaults(suiteName: appGroup) ?? .standard }

    /// Widgets read only the account selected by the app. Stores capture a fixed
    /// context so late responses from a previous account cannot write into it.
    public static var activeAccountID: String? {
        get { defaults.string(forKey: "activeAccountID") }
        set { defaults.set(newValue, forKey: "activeAccountID") }
    }

    public static var activeContext: Context { Context(accountID: activeAccountID) }

    /// Start over: every account context on this iPhone, those signed out here included (signing out keeps their keys
    /// and computers so the same account comes back without a check), and the signed-out context.
    public static func eraseAll(suite: String = appGroup) {
        let defaults = Context(accountID: nil, suite: suite).defaults
        for key in defaults.dictionaryRepresentation().keys where key.hasPrefix("account.") || key.hasPrefix(Context.pushedPrefix) || Context.names.contains(key) {
            defaults.removeObject(forKey: key)
        }
        DeviceIdentity.deleteAll()
        do { try ActivityIconCache.eraseAll() } catch { log.error("Cannot erase activity icons: \(error.localizedDescription)") }
        for file in Context.mirrorCaches(id: nil) { try? FileManager.default.removeItem(at: file) }
        try? FileManager.default.removeItem(at: Context.draftFilesRoot)
    }

    public struct Context: Sendable {
        /// The raw Clerk user ID; nil = the local (signed-out) context.
        public let accountID: String?
        /// The UserDefaults suite (the App Group; tests use their own).
        fileprivate let suite: String
        fileprivate var defaults: UserDefaults { UserDefaults(suiteName: suite) ?? .standard }
        public var id: String { accountID.map { Self.digest($0) } ?? "local" }

        public init(accountID: String?, suite: String = SharedStore.appGroup) {
            self.accountID = accountID
            self.suite = suite
        }

        fileprivate static let names = ["computers", "bots", "usage", "lastComputerId", "composerDrafts", "composerDraftFiles",
                                        "composerDraftRecalls", "threadEditRetries", "threadEditProofs", "computerOrder", "shortcutLeadComputer",
                                        "shareRecipients"]
        /// One key per computer (`pushedWaiting.<id>`), so the app and the notification extension never write over
        /// each other's: each sets or removes only its own.
        fileprivate static let pushedPrefix = "pushedWaiting."
        fileprivate func key(_ name: String) -> String { accountID == nil ? name : "account.\(id).\(name)" }
        public static func digest(_ value: String) -> String {
            SHA256.hash(data: Data(value.utf8)).map { String(format: "%02x", $0) }.joined()
        }
        private func read<T: Decodable>(_ type: T.Type, _ name: String) -> T? {
            defaults.data(forKey: key(name)).flatMap { try? JSONDecoder().decode(type, from: $0) }
        }
        private func write<T: Encodable>(_ value: T?, _ name: String) {
            defaults.set(value.flatMap { try? JSONEncoder().encode($0) }, forKey: key(name))
        }

        /// Computers this context may reach (no secrets: pinned public keys and addresses).
        public var computers: [Computer] {
            get { read([Computer].self, "computers") ?? [] }
            nonmutating set { write(newValue, "computers") }
        }
        /// Device-local ordering, isolated by account.
        public var computerOrder: ComputerOrder? {
            get { read(ComputerOrder.self, "computerOrder") }
            nonmutating set { write(newValue, "computerOrder") }
        }
        /// The widgets' snapshot of every computer's bots.
        public var bots: [BotSnapshot] {
            get { read([BotSnapshot].self, "bots") ?? [] }
            nonmutating set { write(newValue, "bots") }
        }
        /// Each computer's waiting total from its latest alert while the app was away; the app drops a
        /// computer's once its roster has caught up with the host (`IconBadge.settled`).
        public var pushedWaiting: [ComputerID: Int] {
            let prefix = key(Self.pushedPrefix)
            return defaults.dictionaryRepresentation().reduce(into: [:]) { pushed, item in
                if item.key.hasPrefix(prefix), let count = item.value as? Int { pushed[String(item.key.dropFirst(prefix.count))] = count }
            }
        }
        /// Sets (nil: drops) one computer's alert total, leaving the others' untouched.
        public func setPushedWaiting(_ count: Int?, for computerId: ComputerID) {
            defaults.set(count, forKey: key(Self.pushedPrefix + computerId))
        }
        public var usage: [ComputerID: Usage] {
            get { read([ComputerID: Usage].self, "usage") ?? [:] }
            nonmutating set { write(newValue, "usage") }
        }
        /// Unsent text, isolated by account, computer and bot; not a transcript cache.
        public var composerDrafts: [ComputerID: [String: String]] {
            get { read([ComputerID: [String: String]].self, "composerDrafts") ?? [:] }
            nonmutating set { write(newValue, "composerDrafts") }
        }
        /// The files of those drafts, by computer and draft: their copies are in `draftFilesFolder`.
        public var composerDraftFiles: [ComputerID: [String: [SavedDraftFile]]] {
            get { read([ComputerID: [String: [SavedDraftFile]]].self, "composerDraftFiles") ?? [:] }
            nonmutating set { write(newValue, "composerDraftFiles") }
        }
        public var composerDraftRecalls: [ComputerID: [String: [ThreadDraftRecall]]] {
            get { read([ComputerID: [String: [ThreadDraftRecall]]].self, "composerDraftRecalls") ?? [:] }
            nonmutating set { write(newValue, "composerDraftRecalls") }
        }

        public var threadEditRetries: [ComputerID: [String: SavedThreadEditRetry]] {
            get { read([ComputerID: [String: SavedThreadEditRetry]].self, "threadEditRetries") ?? [:] }
            nonmutating set { write(newValue, "threadEditRetries") }
        }

        public var threadEditProofs: [ComputerID: [String: SavedThreadEditProof]] {
            get { read([ComputerID: [String: SavedThreadEditProof]].self, "threadEditProofs") ?? [:] }
            nonmutating set { write(newValue, "threadEditProofs") }
        }

        /// Where the copies of a computer's draft files are: in the caches, which iOS may empty when space runs short
        /// (the draft then comes back without them).
        public func draftFilesFolder(_ computer: ComputerID) -> URL {
            Self.draftFilesRoot.appending(path: id).appending(path: computer)
        }
        fileprivate static var draftFilesRoot: URL { URL.cachesDirectory.appending(path: "codync-draft-files") }

        /// A forgotten computer's draft files and edits tied to its Host.
        public func eraseDrafts(_ computer: ComputerID) {
            if let drafts = composerDrafts[computer] {
                let recalls = composerDraftRecalls[computer]
                // Older moved recalls may have been saved without a recall index.
                composerDrafts[computer] = drafts.filter { key, _ in
                    recalls?[key] == nil && !key.hasPrefix(SharedStore.movedThreadRecallPrefix)
                }
            }
            composerDraftFiles[computer] = nil
            composerDraftRecalls[computer] = nil
            threadEditRetries[computer] = nil
            threadEditProofs[computer] = nil
            try? FileManager.default.removeItem(at: draftFilesFolder(computer))
        }

        /// Whom the share sheet sent to lately, the most recent first (`ShareRecipient.remembered(in:)`).
        public var shareRecipients: [ShareRecipient] {
            get { read([ShareRecipient].self, "shareRecipients") ?? [] }
            nonmutating set { write(newValue, "shareRecipients") }
        }

        /// The computer whose lead a shortcut that names no bot calls (Settings); nil: the first computer with one.
        public var shortcutLeadComputer: ComputerID? {
            get { defaults.string(forKey: key("shortcutLeadComputer")) }
            nonmutating set { defaults.set(newValue, forKey: key("shortcutLeadComputer")) }
        }

        /// The most recently active computer; the Usage widget shows only this one.
        public var lastComputerId: ComputerID? {
            get { defaults.string(forKey: key("lastComputerId")) }
            nonmutating set { defaults.set(newValue, forKey: key("lastComputerId")) }
        }

        /// Deep links carry the context they were made in, so an old widget or activity
        /// can't open another account's bot: `codync://bot/<botId>?scope=<id>&computer=<computerId>`.
        public func botURL(_ ref: BotReference) -> URL {
            var url = URLComponents()
            url.scheme = AppEnvironment.current.urlScheme
            url.host = "bot"
            url.path = "/" + ref.botId
            url.queryItems = [
                URLQueryItem(name: "scope", value: id),
                URLQueryItem(name: "computer", value: ref.computerId),
            ]
            return url.url ?? AppEnvironment.current.link("bot")
        }

        /// The bot a deep link points at, or nil when it belongs to another context or is malformed.
        public func reference(from url: URL) -> BotReference? {
            guard url.scheme == AppEnvironment.current.urlScheme, url.host() == "bot",
                  let items = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems,
                  items.first(where: { $0.name == "scope" })?.value == id,
                  let computer = items.first(where: { $0.name == "computer" })?.value,
                  RelayCrypto.computerIdRaw(computer) != nil else { return nil }
            let botId = String(url.path(percentEncoded: false).dropFirst())
            guard !botId.isEmpty, !botId.contains("/") else { return nil }
            return BotReference(accountId: accountID, computerId: computer, botId: botId)
        }

        /// Deleting the account, or the signed-out context once adopted: device keys, computers, widget snapshot and
        /// caches go.
        public func erase() { erase(keeping: []) }

        /// `erase()`, except for the mirror caches in `kept` (`adopt(from:)`).
        fileprivate func erase(keeping kept: [URL]) {
            for name in Self.names { defaults.removeObject(forKey: key(name)) }
            for computerId in pushedWaiting.keys { setPushedWaiting(nil, for: computerId) }
            DeviceIdentity.delete(context: self)
            do { try ActivityIconCache.erase(context: id) }
            catch { Logger(subsystem: "com.pokai.Codync", category: "CustomIcon").error("Cannot erase activity icons: \(error.localizedDescription)") }
            for file in Self.mirrorCaches(id: id) where !kept.contains(file) { try? FileManager.default.removeItem(at: file) }
            try? FileManager.default.removeItem(at: Self.draftFilesRoot.appending(path: id))
        }

        /// Mirror caches (`BotStore.saveCache`), `codync-mirror-<app>-<id>-<computer>.json`: context `id`'s, or every one.
        fileprivate static func mirrorCaches(id: String?) -> [URL] {
            let caches = URL.cachesDirectory
            return ((try? FileManager.default.contentsOfDirectory(atPath: caches.path())) ?? [])
                .filter { name in name.hasPrefix("codync-mirror-") && id.map { name.contains("-\($0)-") } ?? true }
                .map { caches.appending(path: $0) }
        }
    }
}

// MARK: signed-out pairings move into the account

public extension SharedStore.Context {
    /// What `adopt(from:)` did with the signed-out context's pairings: how many computers came over, and whether
    /// this iPhone's keys came with them (`moved`: this context was new, so they keep working) or they have to be
    /// paired again (`rescan`: this context has its own key).
    struct Adoption: Equatable, Sendable {
        public let computers: Int
        public let keys: AnalyticsEvent.MovedKeys
    }

    /// Signing in: the signed-out context's computers move into this account context, which then erases it. Runs before
    /// this context's stores and keys load. Nil when there was nothing to move.
    func adopt(from local: Self) -> Adoption? {
        guard accountID != nil, local.accountID == nil, local.suite == suite else { return nil }
        let moving = local.computers
        guard !moving.isEmpty || DeviceIdentity.exists(context: local) else { return nil }
        var unmoved: [URL] = []
        defer { local.erase(keeping: unmoved) }
        if !DeviceIdentity.exists(context: self), computers.isEmpty {
            do {
                try DeviceIdentity.move(from: local, to: self)
            } catch {
                log.error("Cannot move the device key: \(error.localizedDescription)")
                return merge(moving, from: local, unmoved: &unmoved)
            }
            for name in Self.names { defaults.set(local.defaults.object(forKey: local.key(name)), forKey: key(name)) }
            unmoved = moveMirrorCaches(from: local)
            moveDraftFiles(from: local)
            return Adoption(computers: moving.count, keys: .moved)
        }
        return merge(moving, from: local, unmoved: &unmoved)
    }

    /// Unsent and failed messages live only in the mirror caches: they come along rather than go with `erase()`.
    /// A rename in one folder: only a cache left at the account's name (it has no computers yet) is in the way.
    /// Returns the caches that couldn't move: `erase` leaves them on disk rather than delete the only copy, though
    /// nothing loads them again (Start over removes them).
    private func moveMirrorCaches(from local: Self, keeping own: Set<ComputerID> = []) -> [URL] {
        var unmoved: [URL] = []
        for file in Self.mirrorCaches(id: local.id) {
            let name = file.lastPathComponent
            // A computer this account already has keeps this account's chat.
            guard let marker = name.range(of: "-\(local.id)-"), !own.contains(where: { name.hasSuffix("-\($0).json") }) else { continue }
            let moved = file.deletingLastPathComponent().appending(path: name.replacingCharacters(in: marker, with: "-\(id)-"))
            do {
                if FileManager.default.fileExists(atPath: moved.path()) { try FileManager.default.removeItem(at: moved) }
                try FileManager.default.moveItem(at: file, to: moved)
            } catch {
                log.error("Cannot move unsent messages: \(error.localizedDescription)")
                unmoved.append(file)
            }
        }
        return unmoved
    }

    /// The drafts came along (`names`): so do their files, or they would go with `erase()`.
    private func moveDraftFiles(from local: Self) {
        let from = Self.draftFilesRoot.appending(path: local.id), to = Self.draftFilesRoot.appending(path: id)
        guard FileManager.default.fileExists(atPath: from.path()) else { return }
        do {
            try? FileManager.default.removeItem(at: to)
            try FileManager.default.moveItem(at: from, to: to)
        } catch {
            log.error("Cannot move the drafts' files: \(error.localizedDescription)")
        }
    }

    /// This context has its own key, so the computers ask to be paired again; their chats and waiting messages come along.
    private func merge(_ moving: [Computer], from local: Self, unmoved: inout [URL]) -> Adoption {
        let known = Set(computers.map(\.id))
        computers += moving.filter { !known.contains($0.id) }
        unmoved = moveMirrorCaches(from: local, keeping: known)
        return Adoption(computers: moving.count, keys: .rescan)
    }
}

public extension SharedStore.Context {
    /// Every usage provider this account's computers have reported, plus Claude and Codex so
    /// there's a choice before the first report. Sorted by name.
    var usageProviders: [(id: String, name: String)] {
        var names = ["claude": "Claude Code", "codex": "Codex"]
        for report in usage.values { for provider in report.providers { names[provider.id] = provider.name } }
        return names.map { (id: $0.key, name: $0.value) }.sorted { $0.name < $1.name }
    }

    /// Computers saved a push switch (`notifications`) before levels: off stays off, on is the default, and the
    /// old field goes. Every account context in `suite`, restored or not; it must run before anything saves computers.
    static func convertPushSwitches(suite: String = SharedStore.appGroup) {
        let defaults = UserDefaults(suiteName: suite) ?? .standard
        for key in defaults.dictionaryRepresentation().keys
        where key == "computers" || (key.hasPrefix("account.") && key.hasSuffix(".computers")) {
            guard let data = defaults.data(forKey: key),
                  var computers = (try? JSONSerialization.jsonObject(with: data)) as? [[String: Any]],
                  computers.contains(where: { $0["notifications"] != nil }) else { continue }
            for index in computers.indices where computers[index].removeValue(forKey: "notifications") as? Bool == false {
                computers[index]["notificationLevel"] = NotificationLevel.off.rawValue
            }
            do { defaults.set(try JSONSerialization.data(withJSONObject: computers), forKey: key) } catch {
                log.error("Cannot convert the push switches: \(error.localizedDescription)")
            }
        }
    }

    /// 2.28.0 kept one push switch for every computer (`notificationsEnabled` in `defaults`). Switched off, it
    /// becomes the switch of every computer saved in `contexts`; the old key goes either way, so this runs once.
    static func splitPushSwitch(from defaults: UserDefaults, into contexts: [Self]) {
        let key = "notificationsEnabled"
        defer { defaults.removeObject(forKey: key) }
        guard defaults.object(forKey: key) as? Bool == false else { return }
        for context in contexts {
            context.computers = context.computers.map { var computer = $0; computer.notificationLevel = .off; return computer }
        }
    }
}
