import SwiftUI

/// A `NotificationDot` as every list draws it: a filled circle, the same size for all three, in the ink (unread),
/// amber (needs you) or the failed red, dimmed once a failure is seen. VoiceOver says what it means; UI tests find it by `dot-<kind>`.
public struct NotificationDotView: View {
    let dot: NotificationDot
    var size: CGFloat
    /// Seen already: a thread's failure once looked at keeps its coral mark, faint.
    var dimmed: Bool
    /// What VoiceOver says instead of the dot's meaning (a phrase to look up): a thread row's mark says its status.
    var label: String?

    public init(_ dot: NotificationDot, size: CGFloat = 10, dimmed: Bool = false, label: String? = nil) {
        self.dot = dot
        self.size = size
        self.dimmed = dimmed
        self.label = label
    }

    public var body: some View {
        Circle()
            .fill(dot.color)
            .frame(width: size, height: size)
            .opacity(dimmed ? 0.45 : 1)
            .accessibilityLabel(L10n.tr(label ?? dot.label))
            .accessibilityIdentifier(dot.accessibilityID)
    }
}

public extension NotificationDot {
    var color: Color {
        switch self {
        case .needsYou: Palette.warning
        case .failed: Palette.dotFailed
        case .unread: Palette.accentFill
        }
    }
}
