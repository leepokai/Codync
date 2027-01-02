import CodyncKit
import SwiftUI

/// Where a message box's words stand.
enum ComposerShape {
    /// In the row of buttons, between them: the box at rest, as low as it gets.
    case beside
    /// Over the row, with the box's whole width: while it is written in.
    case over
    /// Nowhere: the row alone, while it dictates with nothing written yet.
    case unseen
}

/// Whether a message box is written in. What stands around it follows that, and what is opened from it holds it as it is.
@MainActor @Observable final class BoxOpening {
    /// It has the keyboard, or had it when something was opened from it.
    var isOpen = false
    /// A new thread's choices stand over its box: it is open, or its words wait to be sent.
    var showsChoices = false
    /// The model panel is asked for from the box at rest, where its button doesn't show.
    var asksModel = false
    private var holds = 0
    var isHeld: Bool { holds > 0 }

    func askModel(by: AnalyticsEvent.MessageBoxModel) {
        Analytics.shared.capture(.messageBoxModelOpened(by))
        asksModel = true
    }

    fileprivate func hold(_ held: Bool) { holds += held ? 1 : -1 }
}

extension EnvironmentValues {
    @Entry var boxOpening: BoxOpening?
}

extension View {
    /// A panel, a picker or a sheet opened from a message box is up (`isUp`): the box under it stays as it is.
    func holdsBox(_ isUp: Bool, _ opening: BoxOpening? = nil) -> some View { modifier(HoldsBox(isUp: isUp, given: opening)) }

    /// Opens a model panel also as the box at rest asks for it.
    func opensForBox(_ isPresented: Binding<Bool>) -> some View { modifier(OpensForBox(isPresented: isPresented)) }
}

private struct HoldsBox: ViewModifier {
    let isUp: Bool
    let given: BoxOpening?
    @Environment(\.boxOpening) private var around
    private var opening: BoxOpening? { given ?? around }

    func body(content: Content) -> some View {
        content
            .onChange(of: isUp) { opening?.hold(isUp) }
            .onDisappear { if isUp { opening?.hold(false) } }
    }
}

private struct OpensForBox: ViewModifier {
    @Binding var isPresented: Bool
    @Environment(\.boxOpening) private var opening

    func body(content: Content) -> some View {
        content
            .holdsBox(isPresented)
            .onChange(of: opening?.asksModel) {
                guard opening?.asksModel == true else { return }
                opening?.asksModel = false
                isPresented = true
            }
    }
}

/// VoiceOver's way to the model from a box at rest, whose button for it doesn't show: the action says which it is.
struct ModelAction: ViewModifier {
    let name: String?
    let open: () -> Void

    func body(content: Content) -> some View {
        content.accessibilityActions {
            if let name { Button("\(L10n.tr("Model")): \(name)", action: open) }
        }
    }
}

/// ↪ on a box at rest: its chat or thread runs on a fallback, with a dot once the login it stands in for is back.
struct FallbackMark: View {
    let run: FallbackRun
    let open: () -> Void

    var body: some View {
        Button(action: open) {
            Image(systemName: "arrow.turn.down.right")
                .font(.system(size: 13, weight: .semibold))
                .foregroundStyle(Palette.secondary)
                .overlay(alignment: .topTrailing) {
                    if run.headBack { Circle().fill(Palette.accentFill).frame(width: 6, height: 6).offset(x: 5, y: -4) }
                }
                .frame(width: ComposerRow.button, height: ComposerRow.button)
                .contentShape(Circle())
        }
        .buttonStyle(PressScale())
        .accessibilityLabel(L10n.tr("On a fallback"))
        .accessibilityValue(run.headBack ? L10n.tr("Recovered") : "")
        .accessibilityIdentifier("fallback-mark")
    }
}

/// A message box's words and its row of buttons. Both stay the same views from one shape to the next, so the field keeps the
/// keyboard, and a sheet that a button opened stays open.
struct ComposerRows<Words: View, Buttons: View>: View {
    let shape: ComposerShape
    /// What the buttons at each end take of the one row.
    let beside: (leading: CGFloat, trailing: CGFloat)
    /// Takes the keyboard: the box is its field's, also beside the words.
    let write: () -> Void
    @ViewBuilder let words: Words
    @ViewBuilder let buttons: Buttons
    /// A line of the field, as tall as the user's text size makes it.
    @ScaledMetric(relativeTo: .body) private var line: CGFloat = 22

    var body: some View {
        ZStack(alignment: .bottom) {
            words
                .frame(minHeight: shape == .unseen ? 0 : ComposerRow.button)
                // Unseen it still takes what a keyboard types, and keeps the focus.
                .frame(height: shape == .unseen ? 0 : nil, alignment: .top)
                .opacity(shape == .unseen ? 0 : 1)
                .accessibilityHidden(shape == .unseen)
                .padding(.leading, shape == .beside ? beside.leading : 0)
                .padding(.trailing, shape == .beside ? beside.trailing : 0)
                .padding(.top, shape == .over ? Space.s2 : 0)
                .padding(.bottom, shape == .over ? ComposerRow.button + Space.s2 : 0)
            buttons
                .padding(.bottom, shape == .beside ? rise : 0)
        }
        .padding((ComposerRow.height - ComposerRow.button) / 2)
        .background {
            if shape != .unseen {
                Color.clear.contentShape(Rectangle()).onTapGesture(perform: write).accessibilityHidden(true)
            }
        }
    }

    /// Beside large text the buttons stand at the middle of its last line.
    private var rise: CGFloat { max(0, (line + ComposerRow.over * 2 - ComposerRow.button) / 2) }
}

extension View {
    /// What of the row waits for the box to be written in: unseen and out of reach until then, and still there, as a sheet
    /// or a menu it opened stays open when the keyboard goes.
    func waits(_ waits: Bool) -> some View {
        opacity(waits ? 0 : 1).allowsHitTesting(!waits).accessibilityHidden(waits)
    }
}

/// The measures of a message box's row.
enum ComposerRow {
    /// The box at rest: one row.
    static let height: CGFloat = 48
    static let button: CGFloat = 34
    /// How wide the call button is; the others are circles.
    static let call: CGFloat = 46
    /// The room over and under the words, which makes one line as high as a button.
    static let over = Space.s6
}
