import Foundation

/// The one mark at the end of a thread's row ([notification dots](docs/design/notification-dots.md), "Thread rows"):
/// for a thread the user started, its status mark doubles as its notification; a thread a bot started (and every
/// thread from a host before dots) has its plain status mark, with no seen or unseen state.
public enum ThreadMark: Equatable, Sendable {
    /// Unseen, a thread the user started: amber until answered, white for a new reply or done, coral once it failed
    /// or was stopped.
    case dot(NotificationDot)
    /// A thread the user started that failed or was stopped (how it ended) and has been seen: the coral mark, dimmed.
    case seenFailure(WorkTask.Status)
    /// The plain mark: working, waiting, needs you, or failed and stopped (coral, never dimmed).
    case status(WorkTask.Status)

    /// What UI tests find a row by.
    public var accessibilityID: String {
        switch self {
        case let .dot(dot): dot.accessibilityID
        case .seenFailure: "mark-failed-seen"
        case .status(.failed), .status(.stopped): "mark-failed"
        case let .status(status): "mark-\(status.rawValue)"
        }
    }
}

public extension WorkTask {
    /// Its row's mark; nil for nothing (done, and seen if the user started it). A working thread keeps its spinner.
    var threadMark: ThreadMark? {
        if status == .working { return .status(.working) }
        if let dot { return .dot(dot) }
        let failed = status == .failed || status == .stopped
        if origin == .user, failed { return .seenFailure(status) }
        return status == .done ? nil : .status(status)
    }
}
