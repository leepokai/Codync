import CodyncKit
import SwiftUI

/// A setting in a settings card (the model panel's, the bot's model picker): its label, then its value at the end, or
/// under it where both don't fit.
struct SettingLine<Value: View>: View {
    let label: String
    @ViewBuilder let value: Value

    init(_ label: String, @ViewBuilder value: () -> Value) {
        self.label = label
        self.value = value()
    }

    var body: some View {
        WordsRow {
            Text(L10n.tr(label)).font(.subheadline).foregroundStyle(Palette.secondary)
        } beside: {
            value
        }
        .frame(minHeight: 32)
    }
}
