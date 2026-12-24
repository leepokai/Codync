import CodyncKit
import SwiftUI

/// Under a message that didn't go: an error mark, why, and Try again as a text link (the maintainer's call: words, not
/// an icon, here; docs/design/ui-conventions.md). Delete is in the message's long-press menu.
struct FailedSendLine: View {
    let retry: () -> Void

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: Space.s4) {
            Image(systemName: "exclamationmark.circle").foregroundStyle(Palette.danger).accessibilityHidden(true)
            Text(L10n.tr("Failed to send")).foregroundStyle(Palette.secondary)
            Text(verbatim: "·").foregroundStyle(Palette.secondary).accessibilityHidden(true)
            Button(action: retry) {
                // A taller hit area than the caption's line, without moving the row.
                Text(L10n.tr("Try again")).fontWeight(.semibold).padding(.vertical, Space.s8).contentShape(Rectangle()).padding(.vertical, -Space.s8)
            }
            .foregroundStyle(Palette.accent)
            .buttonStyle(PressScale())
        }
        .font(.caption)
        .multilineTextAlignment(.trailing)
    }
}
