import CodyncKit
import SwiftUI

/// The pull request a thread is tied to, in its bar beside Details (the desktop's `PullChip`): its state's symbol, its
/// number and its checks' mark (failing in red); its state and review are in its label. A tap opens it in the browser.
struct PullChip: View {
    let pr: PullRequest
    @Environment(\.openURL) private var openURL

    var body: some View {
        Button {
            Analytics.shared.capture(.linkOpened(.pullRequest))
            openURL(pr.url)
        } label: {
            HStack(spacing: 4) {
                Image(systemName: pr.state.symbol)
                    .font(.footnote.weight(.medium))
                    .foregroundStyle(pr.state == .draft ? Palette.tertiary : Palette.secondary)
                Text(verbatim: "#\(pr.number)")
                    .font(.subheadline.weight(.medium))
                    .monospacedDigit()
                    .foregroundStyle(Palette.text)
                if let checks = pr.checks {
                    Image(systemName: checks.symbol)
                        .font(.caption2.weight(.bold))
                        .foregroundStyle(checks == .failing ? Palette.danger : Palette.tertiary)
                }
            }
            .fixedSize()
        }
        .accessibilityLabel(pr.label { L10n.tr($0) })
        .accessibilityIdentifier("thread-pr")
    }
}
