import CodyncKit
import SwiftUI

/// An artifact to open: its bot and id, and the title to show until its details arrive.
struct ArtifactTarget: Identifiable, Equatable {
    let botId: String
    let id: String
    let title: String
}

/// A temporary `<title>.html` for the share sheet.
struct ArtifactFile: Identifiable {
    let url: URL
    var id: URL { url }
}

extension View {
    /// The share sheet for an artifact's `<title>.html` while `file` is set; the temporary copy goes when it closes.
    func artifactShareSheet(_ file: Binding<ArtifactFile?>) -> some View { modifier(ArtifactShareSheet(file: file)) }
}

private struct ArtifactShareSheet: ViewModifier {
    @Binding var file: ArtifactFile?
    @Environment(BotStore.self) private var model

    func body(content: Content) -> some View {
        content.codyncSheet(item: $file) { shared in
            FileExportSheet(url: shared.url) {
                file = nil
                model.removeArtifactFile(shared.url)
            }
        }
    }
}

/// An artifact full size, in a web view of its own, over the whole screen: close, the title (tap to rename) and share in
/// the sheet's system bar, and a button at the bottom which opens a box for messages about the artifact, which go to the
/// bot as replies to its card. The viewer stays open, and a version the bot publishes meanwhile replaces the one shown.
struct ArtifactView: View {
    let target: ArtifactTarget
    @Environment(BotStore.self) private var model
    @Environment(\.dismissModal) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var renaming: Artifact?
    @State private var sharing: ArtifactFile?
    @State private var shareError: String?

    private var botId: String { target.botId }
    private var artifact: Artifact? { model.artifacts.details[target.id] }
    private var title: String { artifact?.title ?? target.title }

    var body: some View {
        GeometryReader { screen in
            VStack(spacing: 0) {
                header
                content(over: screen.safeAreaInsets.bottom)
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                // A message here replies to the artifact's card, from this chat even when the card is in another chat of its
                // bot's (`chat::replies`); one published without a card (in a workflow step) has nothing to reply to.
                if let artifact, artifact.entryId != nil {
                    ArtifactMessage(botId: botId, artifact: artifact, drafted: model.hasArtifactDraft(artifact))
                }
            }
        }
        .background(Palette.background)
        .onAppear { model.loadArtifact(target.id, botId: botId) }
        .onChange(of: model.artifacts.newest(target.id)) { model.loadArtifact(target.id, botId: botId) }
        .codyncSheet(item: $renaming) { artifact in
            RenameSheet("Rename artifact", prompt: "Artifact title", name: artifact.title) { try await model.renameArtifact(artifact, title: $0) }
        }
        .artifactShareSheet($sharing)
        .tracked(.screenViewed(.artifact))
        .notice("Couldn't open the artifact",
                      isPresented: Binding(get: { shareError != nil }, set: { if !$0 { shareError = nil } }),
                      message: shareError)
    }

    /// The sheet's system bar: the system Close, the title (tap to rename) and share as a system glass button.
    private var header: some View {
        ModalHeader {
            Button { renaming = artifact } label: { Text(title) }
                .buttonStyle(.plain)
                .disabled(artifact == nil)
                .accessibilityHint(L10n.tr("Rename artifact"))
        } trailing: {
            IconButton("Share artifact", systemImage: "square.and.arrow.up") { share() }
                .disabled(model.artifacts.html[target.id] == nil)
        }
    }

    /// `ground`: how much of the bottom the screen itself takes, a keyboard or the Home indicator.
    @ViewBuilder private func content(over ground: CGFloat) -> some View {
        let html = model.artifacts.html[target.id]
        ZStack {
            if let html {
                // The page runs under the sheet's system bar, whose scroll edge blurs it there, and under the message
                // box; it is told how much both cover, and keeps its content clear of them.
                GeometryReader { page in
                    ArtifactWebView(artifactId: target.id, html: html, cover: .init(page.safeAreaInsets, ground: ground))
                        .ignoresSafeArea()
                        .overlay(alignment: .top) { HeaderWash(bar: page.safeAreaInsets.top).ignoresSafeArea() }
                }
                .transition(.opacity)
            } else if let failure = model.artifacts.failures[target.id] {
                VStack(spacing: Space.s6) {
                    Text(L10n.tr("Couldn't open the artifact")).font(.headline).foregroundStyle(Palette.text)
                    Text(L10n.tr(failure)).font(.subheadline).foregroundStyle(Palette.secondary).textSelection(.enabled)
                }
                .multilineTextAlignment(.center)
                .padding(Space.s24)
            } else {
                Spinner(size: 20)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: html?.updatedAt)
    }

    private func share() {
        Task {
            do {
                sharing = ArtifactFile(url: try await model.artifactFile(target.id, botId: botId))
            } catch {
                shareError = error.localizedDescription
            }
        }
    }
}

/// The app's own ground between the page and the system bar, for a page that needn't follow the app's theme: the bar's scroll
/// edge only blurs, in the page's color, and at rest shows nothing, which leaves the title white on a white page in the
/// dark theme. Whole down to the title, then out along a smoothstep, as Android's `ScrollEdge` is over a page.
private struct HeaderWash: View {
    let bar: CGFloat

    var body: some View {
        LinearGradient(stops: Self.stops, startPoint: .top, endPoint: .bottom)
            .frame(height: bar + Space.s24)
            .allowsHitTesting(false)
    }

    private static let stops = (0...10).map { step in
        let at = Double(step) / 10
        let out = max(at - 0.6, 0) / 0.4
        // design-value-ok: how much of its ground the wash holds, not a fill
        return Gradient.Stop(color: Palette.background.opacity((0.9 - 0.25 * at) * (1 - out * out * (3 - 2 * out))), location: at)
    }
}

private extension ArtifactPage.Cover {
    init(_ covered: EdgeInsets, ground: CGFloat) {
        // WebKit throws on an inset below zero.
        self.init(edges: UIEdgeInsets(top: max(covered.top, 0), left: max(covered.leading, 0), bottom: max(covered.bottom, 0), right: max(covered.trailing, 0)),
                  ground: ground)
    }
}
