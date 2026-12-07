import CodyncKit
import SwiftUI
import UIKit

// MARK: - Dialogs

/// A button in a Codync dialog.
public struct DialogAction: Identifiable {
    public let id = UUID()
    public var title: String
    public var destructive: Bool
    /// Off while what the dialog asks for isn't valid yet (a field that doesn't read).
    public var enabled: Bool
    public var action: () -> Void

    public init(_ title: String, destructive: Bool = false, enabled: Bool = true, action: @escaping () -> Void) {
        self.title = title
        self.destructive = destructive
        self.enabled = enabled
        self.action = action
    }
}

/// A text box above a dialog's actions (a name to type), focused as the dialog opens.
public struct DialogField {
    public var placeholder: String
    public var text: Binding<String>
    public var keyboard: UIKeyboardType

    public init(_ placeholder: String, text: Binding<String>, keyboard: UIKeyboardType = .default) {
        self.placeholder = placeholder
        self.text = text
        self.keyboard = keyboard
    }
}

public extension View {
    /// A centered card over a dimmed screen with the actions and Cancel:
    /// the replacement for `confirmationDialog` and `alert`. A `field` sits above the actions;
    /// Return in it runs the first action.
    /// Set `inPlace` only at the navigation root to keep underlying glass unchanged. `onCancel` runs when it closes
    /// without an action (Cancel, or a tap on the dim).
    func codyncDialog(_ title: String, isPresented: Binding<Bool>, message: String? = nil, field: DialogField? = nil,
                      cancel: String? = "Cancel", inPlace: Bool = false, onCancel: (() -> Void)? = nil,
                      actions: @escaping () -> [DialogAction]) -> some View {
        modifier(CodyncDialog(title: title, message: message, field: field, cancel: cancel, inPlace: inPlace,
                              onCancel: onCancel, isPresented: isPresented, actions: actions))
    }
}

private struct CodyncDialog: ViewModifier {
    let title: String
    let message: String?
    let field: DialogField?
    let cancel: String?
    /// Use only above the navigation container so the scrim also covers its toolbar.
    let inPlace: Bool
    let onCancel: (() -> Void)?
    @Binding var isPresented: Bool
    let actions: () -> [DialogAction]
    /// Counts the dismissals: each opening of the in-place card is a fresh card, so one that closed
    /// and reopened before a redraw can't keep its `closed` flag.
    @State private var opening = 0
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func body(content: Content) -> some View {
        if inPlace {
            content
                .allowsHitTesting(!isPresented)
                .accessibilityHidden(isPresented)
                .overlay {
                    if isPresented {
                        DialogCard(title: title, message: message, field: field, cancel: cancel, actions: actions(),
                                   onCancel: onCancel) {
                            isPresented = false
                            opening += 1
                        }
                        .id(opening)
                        .ignoresSafeArea(.container)
                        .transition(.opacity)
                        .onAppear {
                            // A field takes the focus on the next update: don't race it with a keyboard drop.
                            guard field == nil else { return }
                            UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder),
                                                             to: nil, from: nil, for: nil)
                        }
                    }
                }
                .animation(Motion.reduced(Motion.fade, reduceMotion), value: isPresented)
        } else {
            content.codyncOverlay(isPresented: $isPresented) { close in
                DialogCard(title: title, message: message, field: field, cancel: cancel, actions: actions(),
                           onCancel: onCancel, dismiss: close)
            }
        }
    }
}

private struct DialogCard: View {
    let title: String
    let message: String?
    let field: DialogField?
    let cancel: String?
    let actions: [DialogAction]
    let onCancel: (() -> Void)?
    let dismiss: () -> Void
    @FocusState private var typing: Bool
    /// Set once the card begins to close: a second tap or Return during the fade runs nothing.
    @State private var closed = false

    var body: some View {
        ZStack {
            Color.black.opacity(0.35).ignoresSafeArea()
                .onTapGesture { if cancel != nil { cancelled() } }
            VStack(spacing: 14) {
                VStack(spacing: 6) {
                    Text(L10n.tr(title)).font(.headline).foregroundStyle(Palette.text)
                    if let message, !message.isEmpty {
                        Text(L10n.tr(message)).font(.subheadline).foregroundStyle(Palette.secondary)
                    }
                }
                .multilineTextAlignment(.center)
                if let field {
                    TextField(L10n.tr(field.placeholder), text: field.text)
                        .keyboardType(field.keyboard)
                        .textFieldStyle(.plain)
                        .font(.body)
                        .foregroundStyle(Palette.text)
                        .submitLabel(.done)
                        .focused($typing)
                        .onSubmit { if let first = actions.first { run(first) } }
                        .padding(.horizontal, 14)
                        .padding(.vertical, 12)
                        .background(Palette.background, in: Capsule())
                        .task { typing = true }
                }
                DialogButtons(cancelFirst: cancel != nil) {
                    if let cancel {
                        Button(action: cancelled) { Text(L10n.tr(cancel)).frame(maxWidth: .infinity) }
                            .buttonStyle(DialogButtonStyle(destructive: false, prominent: false))
                            .keyboardShortcut(.cancelAction)
                    }
                    ForEach(actions) { action in
                        Button {
                            run(action)
                        } label: {
                            Text(L10n.tr(action.title)).frame(maxWidth: .infinity)
                        }
                        .buttonStyle(DialogButtonStyle(destructive: action.destructive, prominent: true))
                        .disabled(!action.enabled)
                    }
                }
            }
            .padding(18)
            .frame(maxWidth: 320)
            // The shadow is the card's alone: on the stack it would fall under each button too.
            .background(RoundedRectangle(cornerRadius: 22, style: .continuous).fill(Palette.bubbleAgent)
                .shadow(color: .black.opacity(0.25), radius: 24, y: 10))
            .padding(24)
        }
        // One modal container: on the bare stack the trait lands on every element and only the last (Cancel) stays reachable.
        .accessibilityElement(children: .contain)
        .accessibilityAddTraits(.isModal)
    }

    private func cancelled() {
        guard !closed else { return }
        close()
        onCancel?()
    }

    private func close() {
        guard !closed else { return }
        closed = true
        dismiss()
    }

    private func run(_ action: DialogAction) {
        guard !closed, action.enabled else { return }
        close()
        action.action()
    }
}

private struct DialogButtonStyle: ButtonStyle {
    let destructive: Bool
    let prominent: Bool
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.body.weight(.medium))
            .foregroundStyle(destructive ? Color.white : (prominent ? Palette.onAccent : Palette.text))
            .padding(.vertical, 12)
            .padding(.horizontal, 14)
            .background(destructive ? Palette.danger : (prominent ? Palette.accentFill : Palette.bubbleUser), in: Capsule())
            .opacity(isEnabled ? (configuration.isPressed ? 0.85 : 1) : 0.4)
            .scaleEffect(configuration.isPressed ? Motion.pressScale : 1)
            .animation(Motion.press, value: configuration.isPressed)
            .contentShape(Capsule())
    }
}

/// A dialog's answers in one row, Cancel first: equal buttons when every label fits its share, else each label's own
/// width plus an equal part of what's left; only when the labels don't fit side by side do they stack full width,
/// the actions on top and Cancel last.
struct DialogButtons: Layout {
    /// The first subview is Cancel: the stack moves it to the bottom.
    let cancelFirst: Bool
    let spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let natural = subviews.map { $0.sizeThatFits(.unspecified).width }
        let width = proposal.width ?? natural.reduce(0, +) + spacing * CGFloat(max(subviews.count - 1, 0))
        if let widths = Self.row(natural, width: width, spacing: spacing) {
            let heights = zip(subviews, widths).map { $0.sizeThatFits(.init(width: $1, height: nil)).height }
            return CGSize(width: width, height: heights.max() ?? 0)
        }
        let heights = subviews.map { $0.sizeThatFits(.init(width: width, height: nil)).height }
        return CGSize(width: width, height: heights.reduce(0, +) + spacing * CGFloat(max(subviews.count - 1, 0)))
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        let natural = subviews.map { $0.sizeThatFits(.unspecified).width }
        if let widths = Self.row(natural, width: bounds.width, spacing: spacing) {
            var x = bounds.minX
            for (subview, width) in zip(subviews, widths) {
                subview.place(at: CGPoint(x: x, y: bounds.minY), proposal: .init(width: width, height: bounds.height))
                x += width + spacing
            }
            return
        }
        var y = bounds.minY
        for index in Self.stackOrder(subviews.count, cancelFirst: cancelFirst) {
            let size = subviews[index].sizeThatFits(.init(width: bounds.width, height: nil))
            subviews[index].place(at: CGPoint(x: bounds.minX, y: y), proposal: .init(width: bounds.width, height: size.height))
            y += size.height + spacing
        }
    }

    /// Each button's width in one row of `width`, from the labels' own widths; nil when they don't fit side by side.
    static func row(_ natural: [CGFloat], width: CGFloat, spacing: CGFloat) -> [CGFloat]? {
        guard !natural.isEmpty else { return nil }
        let count = CGFloat(natural.count)
        let room = width - spacing * (count - 1)
        if natural.allSatisfy({ $0 <= room / count }) { return Array(repeating: room / count, count: natural.count) }
        let left = room - natural.reduce(0, +)
        return left >= 0 ? natural.map { $0 + left / count } : nil
    }

    /// The order the buttons stack in: Cancel (the first, when there is one) moves to the bottom.
    static func stackOrder(_ count: Int, cancelFirst: Bool) -> [Int] {
        cancelFirst && count > 0 ? Array(1..<count) + [0] : Array(0..<count)
    }
}
