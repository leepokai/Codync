import Foundation

/// What a routine waits for: `agent`'s id, its `name`, and what the user has to do (`sign_in`, `install`).
public struct RoutineSetupNeed: Codable, Hashable, Sendable {
    public var agent: String
    public var name: String
    public var setup: String
}

public struct Routine: Codable, Identifiable, Hashable, Sendable {
    public var id: String
    public var botId: String
    public var name: String
    public var instruction: String
    public var triggers: [RoutineTrigger]
    public var enabled: Bool
    public var createdAt: Int64
    public var updatedAt: Int64
    public var triggerDescriptions: [String]
    public var nextRunAt: Int64?
    public var timeoutSeconds: Int?
    public var lastError: String?
    /// The folder its runs work in, each in a thread of its own; nil = the bot's folder.
    public var folder: String?
    /// Its agent needs the user (a sign-in, an install): its scheduled runs wait until that agent works.
    public var needsSetup: RoutineSetupNeed?

    /// A routine waiting for its agent: the line saying so, untranslated with its `{agent}` filled in by `tr`.
    public func waitingLine(_ tr: (String) -> String = { $0 }) -> String? {
        guard let needsSetup else { return nil }
        let text = needsSetup.setup == "install" ? "Waiting for {agent} to be installed" : "Waiting for {agent} sign-in"
        return tr(text).replacingOccurrences(of: "{agent}", with: needsSetup.name)
    }

    /// A run's time limit when none is set (seconds).
    public static let defaultTimeout = 3600

    /// Its triggers are other than one schedule or one webhook (a one-off time, an interval, several), which the
    /// phones' editor keeps as they are until replaced.
    public var keepsOriginal: Bool { triggers.count != 1 || !["cron", "webhook"].contains(triggers[0].type) }

    /// It runs when something is posted to its URL, so it has a webhook address and key.
    public var hasWebhook: Bool { triggers.contains { $0.type == "webhook" || $0.type == "event" } }

    /// A timeout as typed, in words: whole hours, else whole minutes, else seconds; anything else as typed.
    public static func timeoutText(_ text: String, locale: Locale = .autoupdatingCurrent) -> String {
        guard let seconds = Int(text), seconds >= 0 else { return "\(text)s" }
        let unit: Duration.UnitsFormatStyle.Unit
        if seconds > 0, seconds % 3600 == 0 {
            unit = .hours
        } else if seconds > 0, seconds % 60 == 0 {
            unit = .minutes
        } else {
            unit = .seconds
        }
        return Duration.seconds(seconds).formatted(.units(allowed: [unit], width: .wide).locale(locale))
    }

    /// The timeouts the phones offer (seconds), 1 minute to the host's 24-hour limit; a routine's own other
    /// value (one typed on the desktop, or set by the bot) is kept among them, in order.
    /// `saved` is the routine's stored timeout, so picking another one can be undone in the same editor.
    public static func timeoutChoices(saved: Int?) -> [Int] {
        let presets = [60, 300, 600, 900, 1800, 3600, 7200, 10800, 21600, 43200, 86400]
        guard let saved, saved > 0, !presets.contains(saved) else { return presets }
        return (presets + [saved]).sorted()
    }
}

public struct RoutineTrigger: Codable, Hashable, Sendable {
    public var type: String
    public var seconds: Int64?
    public var at: Int64?
    public var expression: String?
    public var timeZone: String?
    public var source: String?
    public var event: String?
    public var filters: [String: String]?

    public init(type: String, seconds: Int64? = nil, at: Int64? = nil, expression: String? = nil, timeZone: String? = nil) {
        self.type = type
        self.seconds = seconds
        self.at = at
        self.expression = expression
        self.timeZone = timeZone
    }
}

public struct RoutineRun: Codable, Identifiable, Hashable, Sendable {
    public var id: String
    public var routineId: String
    public var botId: String
    public var status: String
    public var createdAt: Int64
    public var finishedAt: Int64?
    public var detail: String?
    /// A retry of a run that failed before acting waits until then.
    public var notBefore: Int64?
    public var isActive: Bool { ["pending", "starting", "running", "recovering"].contains(status) }
}

/// A deadline a bot set for itself: one later turn in its own chat, then it is gone.
public struct FollowUp: Codable, Identifiable, Hashable, Sendable {
    public var id: String
    public var botId: String
    /// When it is due (Unix ms).
    public var at: Int64
    public var note: String
    public var createdAt: Int64

    /// When it happens, for its row, translated: the time today, the date too on another day, as `locale` writes them.
    public func line(locale: Locale, now: Date = .now, calendar: Calendar = .current) -> String {
        let date = Date(milliseconds: at)
        // Due and waiting its turn behind what the bot is doing.
        guard date > now else { return L10n.tr("Follow-up due now") }
        let today = calendar.isDate(date, inSameDayAs: now)
        let when = date.formatted(Date.FormatStyle(date: today ? .omitted : .abbreviated, time: .shortened).locale(locale))
        return L10n.tr("Follow-up at {time}").replacingOccurrences(of: "{time}", with: when)
    }
}

public struct RoutineListing: Codable, Sendable {
    public var routines: [Routine]
    public var runs: [RoutineRun]
    /// The follow-ups still waiting (a host from before them: nil).
    public var followUps: [FollowUp]?
}

/// A routine's webhook: `url` is public through the Codync cloud (nil while the cloud is off),
/// `localUrl` works on the host itself.
public struct RoutineWebhook: Codable, Sendable, Equatable {
    public var url: String?
    public var localUrl: String
    public var key: String
    public var connected: Bool
    /// In no account, so public deliveries can't reach it (older hosts: nil).
    public var needsAccount: Bool?
}

extension HostClient {
    public func routines(botId: String) async throws -> RoutineListing {
        struct Body: Encodable { let botId: String }
        return try await call("routines", Body(botId: botId))
    }

    public func routineAction(_ method: String, botId: String, id: String, enabled: Bool? = nil) async throws {
        struct Body: Encodable { let botId: String; let id: String; let enabled: Bool? }
        let _: Empty = try await call(method, Body(botId: botId, id: id, enabled: enabled))
    }

    /// Drops a follow-up that hasn't happened yet.
    public func cancelFollowUp(botId: String, id: String) async throws {
        struct Body: Encodable { let botId: String; let id: String }
        let _: Empty = try await call("cancelFollowUp", Body(botId: botId, id: id))
    }

    /// Runs a failed run's work again, with the event it had.
    public func retryRoutineRun(botId: String, runId: String) async throws {
        struct Body: Encodable { let botId: String; let runId: String }
        let _: Empty = try await call("retryRoutineRun", Body(botId: botId, runId: runId))
    }

    /// `rotate` replaces the key first; senders using the old one stop working.
    public func routineWebhook(botId: String, id: String, rotate: Bool = false) async throws -> RoutineWebhook {
        struct Body: Encodable { let botId: String; let id: String; let rotate: Bool }
        return try await call("routineWebhook", Body(botId: botId, id: id, rotate: rotate))
    }
}
