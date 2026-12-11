import CodyncKit
import SwiftUI

/// How much of its plan the account a thread runs on has used, as a ring with the percent inside (Claude's header
/// ring): ink while there is room, amber near the limit, coral used up; grey with a dashed track while the reading is
/// out of date.
struct UsageRing: View {
    let plan: PlanRing
    var size: CGFloat = 24

    var body: some View {
        let remaining = plan.remainingPercent
        let tint = plan.outOfDate ? Palette.secondary : (remaining <= 20 ? Palette.danger : remaining <= 50 ? Palette.attention : Palette.added)
        ZStack {
            Circle().stroke(Palette.accentDim, style: StrokeStyle(lineWidth: lineWidth, dash: plan.outOfDate ? [2, 2] : []))
            Circle()
                .trim(from: 0, to: CGFloat(remaining) / 100)
                .stroke(tint, style: StrokeStyle(lineWidth: lineWidth, lineCap: .round))
                .rotationEffect(.degrees(-90))
            Text(verbatim: "\(remaining)")
                .font(.system(size: size * 0.38, weight: .semibold).monospacedDigit())
                .foregroundStyle(tint)
                .minimumScaleFactor(0.6)
        }
        .frame(width: size, height: size)
        .animation(Motion.layout, value: remaining)
        .accessibilityElement()
        .accessibilityLabel(L10n.tr("Usage"))
        .accessibilityValue(plan.outOfDate ? "\(plan.line()), \(L10n.tr("Out of date"))" : plan.line())
    }

    private var lineWidth: CGFloat { max(2, size / 10) }
}

extension PlanRing.Level {
    /// Its color, the ring's and a plan window's bar: ink, amber, coral.
    var tint: Color {
        switch self {
        case .low: Palette.text
        case .near: Palette.attention
        case .exhausted: Palette.dotFailed
        }
    }
}
