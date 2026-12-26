import CodyncKit
import SwiftUI

/// A portable settings snapshot, with no conversation identity or runtime state.
struct BotTemplateView: View {
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var copied = false
    private let template: BotDraft
    private let encoded: String?

    init(draft: BotDraft) {
        var template = draft
        template.id = nil
        template.pinned = nil
        template.hidden = nil
        template.fallbacks = nil
        template.selfFallbacks = nil
        template.threadAgent = nil
        template.threadFallbacks = nil
        // Who reaches a bot and the login profile it runs on belong to its computer, not its setup.
        template.offeredToNetwork = nil
        template.reachableByAssistants = nil
        template.loginProfile = nil
        // The recommended time and size are what a bot has without them.
        if template.idleCompactionAfter == .recommended { template.idleCompactionAfter = nil }
        if template.idleCompactionSize == .recommended { template.idleCompactionSize = nil }
        self.template = template
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        encoded = (try? encoder.encode(template)).flatMap { String(data: $0, encoding: .utf8) }
    }

    var body: some View {
        VStack(spacing: 0) {
        ModalHeader("Create template")
        VStack(alignment: .leading, spacing: Space.s20) {
            Text(template.name).font(.subheadline).foregroundStyle(Palette.secondary)
            Text(L10n.tr("Copy this bot’s settings to reuse as a template. Conversation history and conversation ID are excluded."))
                .font(.callout)
                .foregroundStyle(Palette.secondary)
            ScrollView {
                Text(encoded ?? L10n.tr("Unable to create this template."))
                    .font(.caption.monospaced())
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(Space.s16)
            }
            .background(Palette.surface, in: RoundedRectangle(cornerRadius: Radius.m))
            WordsRow {
                Text(L10n.tr("Includes workspace preferences and agent configuration."))
                    .font(.caption).foregroundStyle(Palette.secondary)
            } beside: {
                Button {
                    Pasteboard.copy(encoded)
                    withAnimation(Motion.reduced(Motion.morph, reduceMotion)) { copied = true }
                } label: {
                    Label(L10n.tr(copied ? "Copied" : "Copy template"), systemImage: copied ? "checkmark" : "square.on.square")
                        .font(.footnote.weight(.semibold))
                        .padding(.horizontal, Space.s14).padding(.vertical, Space.s8)
                        .foregroundStyle(Palette.onAccent)
                        .background(Palette.accentFill, in: Capsule())
                }
                .buttonStyle(.plain)
                .disabled(encoded == nil)
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding([.horizontal, .bottom], Space.s24)
        }
        .background(Palette.background)
    }
}
