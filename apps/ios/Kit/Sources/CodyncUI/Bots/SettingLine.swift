import CodyncKit
import SwiftUI

/// A setting in a settings card (the model panel's, the bot's model picker): its label, then its value at the end.
struct SettingLine<Value: View>: View {
    let label: String
    @ViewBuilder let value: Value

    init(_ label: String, @ViewBuilder value: () -> Value) {
        self.label = label
        self.value = value()
    }

    var body: some View {
        HStack(spacing: Space.s10) {
            Text(L10n.tr(label)).font(.subheadline).foregroundStyle(Palette.secondary)
            Spacer(minLength: Space.s8)
            value
        }
        .frame(minHeight: 32)
    }
}
