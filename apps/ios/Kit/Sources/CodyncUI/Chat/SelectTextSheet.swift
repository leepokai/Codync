import CodyncKit
import SwiftUI
import UIKit

/// Text open for selecting a part of it: a message's, or another chat row's words.
struct TextSelecting: Identifiable {
    let id = UUID()
    let text: String
    /// Starts a reply to the selected part; nil where nothing takes one.
    var reply: ((String) -> Void)?
}

/// Opens text in the Select Text sheet of the screen showing it (`textSelecting`).
struct SelectTextAction: Sendable {
    let action: @MainActor @Sendable (TextSelecting) -> Void

    @MainActor func callAsFunction(_ text: String) { action(TextSelecting(text: text)) }
}

extension EnvironmentValues {
    /// Nil on a screen without the sheet.
    @Entry var selectText: SelectTextAction?
}

extension View {
    /// Shows the text opened inside this view (`selectText`) in one sheet the screen owns, like `imageViewer`.
    func textSelecting(_ selecting: Binding<TextSelecting?>) -> some View {
        environment(\.selectText, SelectTextAction { selecting.wrappedValue = $0 })
            .codyncSheet(item: selecting) { open in
                SelectTextSheet(text: open.text, reply: open.reply.map { reply in
                    { part in
                        selecting.wrappedValue = nil
                        reply(part)
                    }
                })
            }
    }

    /// Copy and Select Text on long-press, for a chat row's words that are no message: a failure, a conclusion, what a
    /// thread was told.
    func copyActions(_ text: String) -> some View { modifier(CopyActions(text: text)) }
}

private struct CopyActions: ViewModifier {
    let text: String
    @Environment(\.selectText) private var selectText

    func body(content: Content) -> some View {
        content
            .contentShape(Rectangle())
            .contextActions { MessageMenu.copyItems(text, selectText: selectText.map { open in { open(text) } }) }
    }
}

/// A message's text as it was written, selectable: Reply on a selection quotes that part in place of the whole message.
struct SelectTextSheet: View {
    let text: String
    /// Starts a reply to the selected part; nil where nothing takes one.
    let reply: ((String) -> Void)?

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Select Text")
            SelectableText(text: text, reply: reply)
        }
        .background(Palette.background)
    }
}

/// SwiftUI's `Text` doesn't say what is selected in it, so this text is a `UITextView`, whose edit menu gains Reply.
private struct SelectableText: UIViewRepresentable {
    let text: String
    let reply: ((String) -> Void)?

    func makeCoordinator() -> Coordinator { Coordinator(reply: reply) }

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.isEditable = false
        view.backgroundColor = .clear
        view.font = .preferredFont(forTextStyle: .body)
        view.adjustsFontForContentSizeCategory = true
        view.textColor = UIColor(Palette.text)
        view.textContainerInset = UIEdgeInsets(top: Space.s4, left: Space.s16, bottom: Space.s24, right: Space.s16)
        view.showsVerticalScrollIndicator = false
        view.delegate = context.coordinator
        view.accessibilityIdentifier = "select-text"
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        if view.text != text { view.text = text }
        context.coordinator.reply = reply
    }

    @MainActor final class Coordinator: NSObject, UITextViewDelegate {
        var reply: ((String) -> Void)?

        init(reply: ((String) -> Void)?) { self.reply = reply }

        func textView(_ textView: UITextView, editMenuForTextIn range: NSRange, suggestedActions: [UIMenuElement]) -> UIMenu? {
            guard let reply, range.length > 0, let selected = Range(range, in: textView.text) else { return nil }
            let part = String(textView.text[selected])
            let action = UIAction(title: L10n.tr("Reply"), image: UIImage(systemName: "arrowshape.turn.up.left")) { _ in reply(part) }
            return UIMenu(children: [action] + suggestedActions)
        }
    }
}
