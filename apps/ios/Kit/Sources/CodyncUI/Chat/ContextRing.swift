import CodyncKit
import SwiftUI

/// How full a thread's conversation is, as a ring with the percent inside (Claude's header ring): ink while there is
/// room, amber near the window's end.
struct ContextRing: View {
    let context: WorkTask.Context
    var size: CGFloat = 24

    var body: some View {
        let tint = context.isNearFull ? Palette.attention : Palette.text
        ZStack {
            Circle().stroke(Palette.accentDim, lineWidth: lineWidth)
            Circle()
                .trim(from: 0, to: CGFloat(context.percent) / 100)
                .stroke(tint, style: StrokeStyle(lineWidth: lineWidth, lineCap: .round))
                .rotationEffect(.degrees(-90))
            Text(verbatim: "\(context.percent)")
                .font(.system(size: size * 0.38, weight: .semibold).monospacedDigit())
                .foregroundStyle(tint)
                .minimumScaleFactor(0.6)
        }
        .frame(width: size, height: size)
        .animation(Motion.layout, value: context.percent)
        .accessibilityElement()
        .accessibilityLabel(L10n.tr("Context"))
        .accessibilityValue(L10n.fill(L10n.tr("{percent}% full"), ["percent": String(context.percent)]))
    }

    private var lineWidth: CGFloat { max(2, size / 10) }
}
