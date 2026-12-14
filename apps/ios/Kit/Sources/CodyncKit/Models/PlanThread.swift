import Foundation

// Plan threads (docs/plans/plan-threads.md): a thread that reads and plans with the user, held read only, saving its plan
// in versions (`readPlan`); work starts from it on the user's word (its start card, or `/start` typed in it). What a
// plan's or a working thread's row adds, what its entries carry, and what `readPlan` answers. The same rules read the
// same on Android (`Plans.kt`) and the desktop (`shared/plans.ts`).

public extension WorkTask {
    /// What a task is (its row's `kind`): ordinary work, or a plan thread's plan. One this app doesn't know is work.
    enum Kind: String, Codable, Sendable {
        case work, plan
    }

    /// What keeps a plan thread from changing anything (its row's `hold`).
    enum PlanHold: String, Codable, Sendable {
        /// The agent's own read-only mode, with Codync's check on every request.
        case mode
        /// Codync answers every request the agent asks.
        case gate
        /// The agent can't be held, so it works on a throwaway copy of the folder.
        case copy
        /// The OS sandbox: the agent keeps its usual mode, and nothing it runs can change the folder.
        case sandbox

        /// What a tap on the read-only line says (a phrase to look up).
        public var explanation: String {
            switch self {
            case .mode: "The agent's read-only mode and Codync's check keep it from changing anything."
            case .gate: "Codync answers every request it makes: only reading and read-only commands go through."
            case .copy: "This agent can't be held read only, so it works on a throwaway copy of the folder; nothing it changes reaches your files."
            case .sandbox: "The OS sandbox keeps it from changing your files, and the agent works in its usual mode."
            }
        }
    }

    /// The line a plan adds to what holds it where the OS sandbox doesn't hold it on this computer: why, translated
    /// around the host's reason.
    var unisolatedLine: String? {
        sandboxReason.map { L10n.fill(L10n.tr("Plan threads aren't isolated by the OS sandbox on this computer: {reason}"), ["reason": $0]) }
    }

    /// What a tap on a plan's read-only line says: what holds it, and why the OS sandbox doesn't, where it doesn't.
    var holdExplanation: String {
        [L10n.tr((hold ?? .mode).explanation), unisolatedLine].compactMap { $0 }.joined(separator: "\n\n")
    }

    /// The plan a working task was started from (its row's `fromPlan`): the plan's task and the version it started from.
    struct FromPlan: Codable, Hashable, Sendable {
        public var task: String
        public var version: Int

        public init(task: String, version: Int) {
            self.task = task
            self.version = version
        }
    }

    /// Whether it is a plan thread's.
    var isPlan: Bool { kind == .plan }

    /// The line under a plan thread's title (a phrase to look up).
    static let planReadOnlyLine = "Planning · read only"

    /// An open plan's row line, between its turns (a phrase to look up).
    static let planOpenLine = "Planning"
}

/// A saved version of a plan: its number, its first heading and when it was saved (a plan's row's `planDoc`, a `Plan
/// saved` row's, and each of `readPlan`'s `versions`). Lenient: one without a version reads as none.
public struct PlanVersion: Codable, Hashable, Sendable, Identifiable {
    public var version: Int
    public var title: String
    /// Milliseconds; 0 where the host didn't say (a `Plan saved` row).
    public var savedAt: Int64

    public var id: Int { version }

    public init(version: Int, title: String, savedAt: Int64 = 0) {
        self.version = version
        self.title = title
        self.savedAt = savedAt
    }

    public init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        version = try c.decode(Int.self, forKey: .version)
        title = (try? c.decodeIfPresent(String.self, forKey: .title)) ?? ""
        savedAt = (try? c.decodeIfPresent(Int64.self, forKey: .savedAt)) ?? 0
    }

    /// `v3`, as the header's button and the version menu name it.
    public var label: String { "v\(version)" }
}

/// A plan as `readPlan` answers it: the version asked for (the latest by default) with its Markdown, and every version,
/// newest first.
public struct PlanText: Decodable, Hashable, Sendable {
    public var doc: PlanVersion
    public var text: String
    public var versions: [PlanVersion]

    public init(doc: PlanVersion, text: String, versions: [PlanVersion]) {
        self.doc = doc
        self.text = text
        self.versions = versions
    }

    private enum CodingKeys: String, CodingKey { case text, versions }

    public init(from decoder: Decoder) throws {
        doc = try PlanVersion(from: decoder)
        let c = try decoder.container(keyedBy: CodingKeys.self)
        text = (try? c.decodeIfPresent(String.self, forKey: .text)) ?? ""
        let listed = (try? c.decodeIfPresent([Lenient<PlanVersion>].self, forKey: .versions))?.compactMap(\.value) ?? []
        versions = listed.isEmpty ? [doc] : listed
    }

    /// Whether `error` is `readPlan`'s answer before the first save: the sheet says "No plan saved yet", not an error.
    public static func isNoPlanYet(_ error: any Error) -> Bool {
        error.localizedDescription.localizedCaseInsensitiveContains("no plan saved yet")
    }
}

/// A plan's links to the work started from it, and a working thread's to its plan: each a task of the same bot.
public struct PlanLinks: Equatable, Sendable {
    /// The working threads started from it (`Working · <title>`), the ones `work` still has, in the order they started.
    public var working: [WorkTask]
    /// The plan it started from (`From plan · <title> · v<version>`) and that version; nil for none, or one `work` lacks.
    public var from: (plan: WorkTask, version: Int)?

    public var isEmpty: Bool { working.isEmpty && from == nil }

    /// `task`'s links among its bot's `work` (its older threads included).
    public init(_ task: WorkTask, work: [WorkTask]) {
        let byId = Dictionary(work.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
        working = task.isPlan ? task.started.compactMap { byId[$0] } : []
        from = task.fromPlan.flatMap { link in byId[link.task].map { ($0, link.version) } }
    }

    public static func == (a: Self, b: Self) -> Bool {
        a.working == b.working && a.from?.plan == b.from?.plan && a.from?.version == b.from?.version
    }

    /// `Working · <title>`.
    public static func workingLine(_ task: WorkTask) -> String {
        L10n.fill(L10n.tr("Working · {title}"), ["title": task.title])
    }

    /// `From plan · <title> · v3`.
    public static func fromLine(_ plan: WorkTask, version: Int) -> String {
        L10n.fill(L10n.tr("From plan · {title} · v{version}"), ["title": plan.title, "version": String(version)])
    }
}
