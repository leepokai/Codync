import CodyncKit
import SwiftUI

/// The model's effort, with stops from the harness rather than a fixed list: its name and the level it runs at (the
/// chosen one, else the agent's own, else the middle one) over a stepped track (Android `ReasoningSlider`), filled with a
/// fine dot grid up to the knob. Landing on the agent's own level removes the override, so the bot keeps following the
/// agent.
struct ReasoningSlider: View {
    let option: AgentModels.Option
    @Binding var selection: String?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var levels: [AgentModels.Option.Value] { option.values }
    private var shown: Int { option.restingLevel(selection) }
    private var levelName: String { levels.indices.contains(shown) ? L10n.tr(levels[shown].name) : "" }

    var body: some View {
        VStack(spacing: 4) {
            SettingLine(option.name) {
                Text(levelName).font(.subheadline).foregroundStyle(Palette.text)
                    .contentTransition(.opacity)
                    .animation(Motion.reduced(Motion.fade, reduceMotion), value: levelName)
            }
            if levels.count > 1 { track }
        }
    }

    private var track: some View {
        GeometryReader { geometry in
            let travel = max(0, geometry.size.width - 36)
            let last = levels.count - 1
            let x = CGFloat(shown) / CGFloat(last) * travel
            ZStack(alignment: .leading) {
                // The field fill step, a tint of the ink, so the track shows on a card (the panel) and on the page (Settings).
                Capsule().fill(Palette.text.opacity(0.06)).frame(height: 36)
                Canvas { context, size in
                    let columns = Int(size.width / 6)
                    for column in 0...columns {
                        let opacity = 0.5 * Double(column) / Double(max(1, columns))
                        for row in 0..<6 {
                            let rect = CGRect(x: CGFloat(column) * 6, y: CGFloat(row) * 6 + 2, width: 2, height: 2)
                            context.fill(Path(ellipseIn: rect), with: .color(Palette.text.opacity(opacity)))
                        }
                    }
                }
                .frame(height: 36)
                .mask(alignment: .leading) { Capsule().frame(width: x + 36) }
                .accessibilityHidden(true)
                ForEach(levels.indices, id: \.self) { stop in
                    Circle().fill(Palette.secondary).frame(width: 4, height: 4)
                        .offset(x: 16 + CGFloat(stop) / CGFloat(last) * travel)
                }
                Circle().fill(Palette.text).frame(width: 30, height: 30).offset(x: 3 + x)
            }
            .frame(height: 36)
            .contentShape(Rectangle())
            .gesture(DragGesture(minimumDistance: 0).onChanged { gesture in
                guard travel > 0 else { return }
                let position = min(1, max(0, (gesture.location.x - 18) / travel))
                pick(Int((position * CGFloat(last)).rounded()))
            })
            .accessibilityElement(children: .ignore)
            .accessibilityLabel(L10n.tr(option.name))
            .accessibilityValue(levelName)
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment: pick(shown + 1)
                case .decrement: pick(shown - 1)
                @unknown default: break
                }
            }
            .accessibilityIdentifier("effort-slider")
        }
        .frame(height: 36)
        .animation(Motion.reduced(Motion.hover, reduceMotion), value: shown)
    }

    private func pick(_ index: Int) {
        guard levels.indices.contains(index) else { return }
        // Against what is saved, not what shows: the middle level shown by default can be saved, and the agent's own
        // level clears a saved one the model no longer lists.
        let next = option.selection(at: index)
        if next != selection { selection = next }
    }
}
