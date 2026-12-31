import CodyncKit
import SwiftUI

/// Where the user writes about an artifact, over the end of its page: a glass button in the corner, so the page has the
/// screen to itself, which grows into the chat's message box and shrinks back once a message went out or the box is
/// folded. What was typed and attached stays in the store either way (`BotStore.artifactDraftKey`).
struct ArtifactMessage: View {
    let botId: String
    let artifact: Artifact
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    /// What opened the box; nil while it is folded.
    @State private var opened: AnalyticsEvent.ArtifactBoxToggle?
    @Namespace private var glass
    /// VoiceOver goes from the folded box to the button in its place.
    @AccessibilityFocusState private var onButton: Bool

    /// `drafted`: a message was left unsent here (`BotStore.hasArtifactDraft`), so the box opens with the artifact.
    init(botId: String, artifact: Artifact, drafted: Bool) {
        self.botId = botId
        self.artifact = artifact
        _opened = State(initialValue: drafted ? .draft : nil)
    }

    var body: some View {
        // No spacing: glass lying close, such as the command list over the box, would flow together.
        GlassEffectContainer(spacing: 0) {
            if let opened {
                Composer(botId: botId, replyingTo: .constant(nil),
                         about: ArtifactBox(artifact: artifact, takesKeyboard: opened == .button, glass: glass, fold: fold))
            } else {
                button
            }
        }
        .padding(.bottom, Space.s8)
        .environment(\.glassOverPage, true)
        .onAppear { if opened == .draft { report(open: true, by: .draft) } }
    }

    private var button: some View {
        let label = Composer.placeholder(about: artifact)
        return Button {
            withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { opened = .button }
            report(open: true, by: .button)
        } label: {
            Image(systemName: "text.bubble")
                .font(.system(size: 18, weight: .medium))
                .foregroundStyle(Palette.text)
                // As tall as the box's corners are round, so opening only changes its size.
                .frame(width: Radius.xl * 2, height: Radius.xl * 2)
                .contentShape(Circle())
        }
        .buttonStyle(PressScale())
        .glass(in: RoundedRectangle(cornerRadius: Radius.xl, style: .continuous), as: .button)
        .glassEffectID(ArtifactBox.glassID, in: glass)
        .accessibilityLabel(label)
        .accessibilityFocused($onButton)
        .help(label)
        .frame(maxWidth: .infinity, alignment: .trailing)
        .padding(.horizontal, Space.s16)
        .padding(.top, Space.s6)
        .padding(.bottom, Space.s8)
    }

    private func fold(by what: AnalyticsEvent.ArtifactBoxToggle) {
        report(open: false, by: what)
        withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { opened = nil }
        onButton = true
    }

    private func report(open: Bool, by what: AnalyticsEvent.ArtifactBoxToggle) {
        Analytics.shared.capture(.artifactBoxToggled(open: open, by: what, draft: model.hasArtifactDraft(artifact)))
    }
}

/// The message box over an artifact's page (`Composer.about`): every message in it is a reply to the artifact's card,
/// from a draft of its own.
struct ArtifactBox {
    static let glassID = "message"

    let artifact: Artifact
    /// The user opened it, to write.
    let takesKeyboard: Bool
    /// The glass it shares with the button it folds into.
    let glass: Namespace.ID
    /// Folds it, once the user asks or a message went out.
    let fold: (AnalyticsEvent.ArtifactBoxToggle) -> Void
}
