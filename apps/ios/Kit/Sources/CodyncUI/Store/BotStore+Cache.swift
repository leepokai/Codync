import CodyncKit
import Foundation

extension BotStore {
    private struct Cache: Codable, Sendable {
        /// What the copy was synced under (`syncStamp`); another stamp means refetch everything.
        var stamp: String?
        var hostId: String?
        var rev: Int64
        var chatHistoryRevision: Int64?
        var restoringRoster: Set<String>?
        var bots: [Bot]
        var entries: [Entry]
        var icons: [String: CustomIcon]?
        /// *Show bot threads' status* as the last `hello` had it, so the Threads list opens in its last order.
        var botThreadStatus: Bool?
        /// The older threads the Threads list had paged, shown until the first page is asked again.
        var olderThreads: [OlderThread]?
    }

    /// Raise when the app starts to need a field the rows it cached may lack (3: `maxThreads: null`, Unlimited,
    /// which older apps left out of their copy; 4: a thread's `origin` and `dot`; 5: a shared file's `preview`,
    /// which a copy made by the older app lacks even when the computer already sends it; 6: a plan's `hold`, whose
    /// `sandbox` older apps left out of their copy).
    nonisolated static let mirrorFormat = 6

    /// The mirror format and the host's store schema (its version on a host that sends none): updates of the app
    /// or the host that keep both keep the copy and its cursor.
    static func syncStamp(_ hello: Hello) -> String {
        "\(mirrorFormat):\(hello.schema.map { "schema \($0)" } ?? hello.version)"
    }

    /// Per app, context and computer (`SharedStore.Context.erase()` removes a context's files).
    private var cacheURL: URL {
        URL.cachesDirectory.appending(path: "codync-mirror-\(Bundle.main.bundleIdentifier ?? "app")-\(storage.id)-\(computer.id).json")
    }

    func loadCache() {
        // A cache synced under another stamp still shows at once; the next hello fetches everything
        // again underneath it.
        guard let data = try? Data(contentsOf: cacheURL),
              let cache = try? JSONDecoder().decode(Cache.self, from: data) else { return }
        cacheStamp = cache.stamp ?? ""
        hostId = cache.hostId
        rev = cache.rev
        chatHistoryRevision = cache.chatHistoryRevision ?? 0
        restoringRoster = cache.restoringRoster
        if restoringRoster != nil { refetched = [] }
        bots = Dictionary(cache.bots.map { ($0.id, $0) }, uniquingKeysWith: { a, _ in a })
        entries = Dictionary(grouping: cache.entries.map(Self.afterRelaunch), by: \.botId)
        applyIcons(cache.icons ?? [:])
        cachedBotThreadStatus = cache.botThreadStatus
        olderThreads = OlderThreadList(cached: cache.olderThreads ?? [])
    }

    /// A message on its way when the app went may or may not have arrived: failed, with a Resend that reuses its nonce.
    /// If the computer got it, the events catch-up replaces it by clientNonce.
    private static func afterRelaunch(_ entry: Entry) -> Entry {
        guard entry.id.hasPrefix("local-"), entry.data.status == "sending" else { return entry }
        var entry = entry
        entry.data.status = "failed"
        return entry
    }

    func scheduleSave() {
        guard !retired else { return }
        saveTask?.cancel()
        saveTask = Task {
            try? await Task.sleep(for: .seconds(2))
            if !Task.isCancelled { saveCache() }
        }
    }

    /// Takes the copy here, then encodes and writes it off the main thread (`BackgroundWrite`), after the copies taken
    /// before it.
    public func saveCache() {
        guard !retired else { return }
        let entries = entries
        let cachedBots = bots.values.map { bot in var bot = bot; bot.customIcon = nil; return bot }
        // Saved partway through a refetch, the cache says so: the next launch begins it again.
        let stamp = refetched == nil ? cacheStamp ?? "" : ""
        let (hostId, rev, icons, botThreadStatus, olderThreads) = (hostId, rev, icons, knownBotThreadStatus, olderThreads.shown)
        let (historyRevision, roster) = (chatHistoryRevision, restoringRoster)
        let url = cacheURL
        BackgroundWrite.enqueue("Save chats") {
            let cache = Cache(stamp: stamp, hostId: hostId, rev: rev, chatHistoryRevision: historyRevision,
                              restoringRoster: roster, bots: cachedBots, entries: Self.kept(entries), icons: icons,
                              botThreadStatus: botThreadStatus, olderThreads: olderThreads)
            if let data = try? JSONEncoder().encode(cache) {
                try? data.write(to: url, options: .atomic)
            }
        }
    }

    /// The newest 200 entries per bot; older ones page in from the host. Local messages the computer may not have stay
    /// visible so they can be cancelled or retried after a relaunch.
    private nonisolated static func kept(_ entries: [String: [Entry]]) -> [Entry] {
        entries.values.flatMap { list in
            list.filter { !$0.id.hasPrefix("local-") }.suffix(200)
                + list.filter { $0.id.hasPrefix("local-") && ["sending", "waiting", "held", "delivering", "failed"].contains($0.data.status) }
        }
    }
}
