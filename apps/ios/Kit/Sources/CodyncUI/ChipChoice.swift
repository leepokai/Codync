import CodyncKit
import SwiftUI

/// Picks one of a few short values shown all at once, as chips that wrap onto more lines when the width runs out
/// (a routine's Repeat and weekday): the chosen one on a filled capsule. The desktop's `ChipChoice`.
public struct ChipChoice<ID: Hashable>: View {
    @Binding var selection: ID
    let options: [(id: ID, label: String)]
    @Namespace private var chip
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(selection: Binding<ID>, options: [(id: ID, label: String)]) {
        _selection = selection
        self.options = options
    }

    public var body: some View {
        WrapLayout(spacing: Space.s6, fill: .greedy) {
            ForEach(options, id: \.id) { option in
                let on = option.id == selection
                Button {
                    withAnimation(Motion.reduced(Motion.morph, reduceMotion)) { selection = option.id }
                } label: {
                    Text(L10n.tr(option.label))
                        .font(.subheadline.weight(on ? .medium : .regular))
                        .foregroundStyle(on ? Palette.text : Palette.secondary)
                        .lineLimit(1)
                        .padding(.horizontal, Space.s12)
                        .padding(.vertical, Space.s8)
                        .background {
                            if on { Capsule().fill(Palette.bubbleUser).matchedGeometryEffect(id: "chip", in: chip) }
                        }
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }
}
