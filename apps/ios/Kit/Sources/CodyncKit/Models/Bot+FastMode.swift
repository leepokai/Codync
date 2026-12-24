import Foundation

/// Fast mode in the model panel and bot settings; the host reports what the agent offers
/// (`fastModeSupport`, `fastModeIssue`): docs/features/marketplace.md, "Fast mode".
public extension Bot {
    enum FastModeState: Sendable { case on, off, refused }

    /// An agent bot unless its agent said it has no Fast mode (an unknown one may: its first session
    /// settles it), or one that has it on (so it can be turned off).
    var fastModeShown: Bool {
        !isGroup && (fastMode || fastModeSupport != "unsupported")
    }

    var fastModeState: FastModeState {
        guard fastMode else { return .off }
        return fastModeSupport == "refused" ? .refused : .on
    }

    /// Why it isn't in effect, when the agent turned it off itself.
    var fastModeRefusal: String? {
        guard fastModeState == .refused else { return nil }
        return L10n.fill(L10n.tr("The agent turned it off: {reason}. Switch it off and on to try again."), ["reason": fastModeIssue ?? L10n.tr("not available")])
    }
}
