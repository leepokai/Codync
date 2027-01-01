import CodyncKit
import SwiftUI

extension PullRequest.State {
    /// Its glyph's color: GitHub's, so the state reads at a glance; a draft is grey.
    var tint: Color {
        switch self {
        case .open: Palette.pullOpen
        case .draft: Palette.tertiary
        case .merged: Palette.pullMerged
        case .closed: Palette.pullClosed
        }
    }

    /// Its glyph: GitHub's Octicon for the state (git-pull-request, git-pull-request-draft, git-merge,
    /// git-pull-request-closed; MIT, in `PullIcons.xcassets`, drawn as a template), the same paths as the desktop's
    /// `pull-glyphs.ts` and Android's `pull_*` drawables.
    var glyph: Image { Image("pull-\(rawValue)", bundle: .module) }
}

/// A pull request's state, alone: its Octicon in the state's color (the desktop's `PullGlyph`).
private struct PullGlyph: View {
    let pr: PullRequest
    var size: CGFloat

    var body: some View {
        pr.state.glyph
            .resizable()
            .scaledToFit()
            .frame(width: size, height: size)
            .foregroundStyle(pr.state.tint)
    }
}

/// The pull request a thread is tied to, in its bar beside Details (the desktop's `PullChip`): its state's Octicon in
/// the state's color, nothing else; its number, state, checks and review are in its label. A tap opens it in the
/// browser.
struct PullChip: View {
    let pr: PullRequest
    @Environment(\.openURL) private var openURL

    var body: some View {
        Button {
            openURL.open(pr.url, as: .pullRequest)
        } label: {
            PullGlyph(pr: pr, size: 18)
        }
        .accessibilityLabel(pr.label { L10n.tr($0) })
        .accessibilityIdentifier("thread-pr")
    }
}

/// In a Threads row, before its mark: the state's Octicon. A tap opens the pull request, not the thread; VoiceOver
/// reaches it through the row's menu (Open pull request).
struct PullRowMark: View {
    let pr: PullRequest
    @Environment(\.openURL) private var openURL

    var body: some View {
        Button {
            openURL.open(pr.url, as: .pullRequest)
        } label: {
            PullGlyph(pr: pr, size: 15)
                .padding(Space.s4)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityHidden(true)
        .accessibilityIdentifier("thread-row-pr")
    }
}
