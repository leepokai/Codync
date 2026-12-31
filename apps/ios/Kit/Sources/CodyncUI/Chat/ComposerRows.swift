import CodyncKit
import SwiftUI

/// Where a message box's words stand.
enum ComposerShape {
    /// In the row of buttons, between them: the box at rest, as low as it gets.
    case beside
    /// Over the row, with the box's whole width: tapped, or with words in it.
    case over
    /// Nowhere: the row alone, while it dictates with nothing written yet.
    case unseen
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
