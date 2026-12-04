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
        let height: CGFloat = 36, edge = height / 2, knob: CGFloat = 30, stopSize: CGFloat = 4
        return GeometryReader { geometry in
            let travel = max(0, geometry.size.width - height)
            let last = levels.count - 1
            let x = CGFloat(shown) / CGFloat(last) * travel
            let pickAt = { (locationX: CGFloat) in
                guard travel > 0 else { return }
                let position = min(1, max(0, (locationX - edge) / travel))
                pick(Int((position * CGFloat(last)).rounded()))
            }
            ZStack(alignment: .leading) {
                Capsule().fill(Palette.field).frame(height: height)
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
                .frame(height: height)
                .mask(alignment: .leading) { Capsule().frame(width: x + height) }
                .accessibilityHidden(true)
                ForEach(levels.indices, id: \.self) { stop in
                    Circle().fill(Palette.secondary).frame(width: stopSize, height: stopSize)
                        .offset(x: edge - stopSize / 2 + CGFloat(stop) / CGFloat(last) * travel)
                }
                Circle().fill(Palette.text).frame(width: knob, height: knob).offset(x: edge - knob / 2 + x)
            }
            .frame(height: height)
            .contentShape(Rectangle())
            // Nothing is picked on touch-down: a tap picks where it lands, and only a sideways drag moves the knob, so a
            // vertical swipe that starts on the track still scrolls the page or pulls the sheet down.
            .onTapGesture { location in pickAt(location.x) }
            .simultaneousGesture(DragGesture(minimumDistance: 10).onChanged { gesture in
                guard abs(gesture.translation.width) > abs(gesture.translation.height) else { return }
                pickAt(gesture.location.x)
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
        .frame(height: height)
        .animation(Motion.reduced(Motion.hover, reduceMotion), value: shown)
    }

    private func pick(_ index: Int) {
        guard levels.indices.contains(index) else { return }
        // A tick each time the knob reaches another level.
        if index != shown { UISelectionFeedbackGenerator().selectionChanged() }
        // Against what is saved, not what shows: the middle level shown by default can be saved, and the agent's own
        // level clears a saved one the model no longer lists.
        let next = option.selection(at: index)
        if next != selection { selection = next }
    }
}
