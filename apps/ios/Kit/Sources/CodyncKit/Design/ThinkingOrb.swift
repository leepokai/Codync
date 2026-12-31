import SwiftUI

public extension EnvironmentValues {
    /// Nothing here is on the screen, though it is laid out (a closed drawer): what moves by itself rests.
    @Entry var standsStill = false
}

/// The halftone thinking orb: what a bot is doing, as light flowing over a fixed dot grid.
/// Supply an adjacent status label; this decorative view is hidden from VoiceOver.
public struct ThinkingOrb: View {
    public enum State: String, CaseIterable, Sendable {
        case working, searching, listening, connecting, shaping
    }

    let state: State
    let size: CGFloat
    let color: Color
    let animated: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @Environment(\.standsStill) private var standsStill
    @SwiftUI.State private var visible = false
    @SwiftUI.State private var epoch = Date.now

    public init(state: State = .working, size: CGFloat = 16, color: Color = Palette.text, animated: Bool = true) {
        self.state = state
        self.size = size
        self.color = color
        self.animated = animated
    }

    public var body: some View {
        let running = animated && !reduceMotion && !standsStill && visible && scenePhase == .active
        // One view whether it runs or rests: swapping a TimelineView for a still drawing as `visible` flips made a
        // `List` cell that shows it (the folder picker's loading row) resize, reappear and flip it again, forever.
        TimelineView(.animation(minimumInterval: 1.0 / 30, paused: !running)) { timeline in
            drawing(time: ThinkingOrbGeometry.rest(state) + (running ? timeline.date.timeIntervalSince(epoch) : 0))
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
        .onAppear { epoch = .now; visible = true }
        .onDisappear { visible = false }
        .onChange(of: running) { _, isRunning in if isRunning { epoch = .now } }
    }

    private func drawing(time: Double) -> some View {
        let dots = ThinkingOrbGeometry.frame(state: state, size: size, time: time)
        return Canvas { context, _ in
            // Tintable ink, so it blends with cards, wallpaper and accessory rendering.
            for dot in dots {
                let rect = CGRect(x: dot.x - dot.radius, y: dot.y - dot.radius, width: dot.radius * 2, height: dot.radius * 2)
                context.fill(Path(ellipseIn: rect), with: .color(color.opacity(dot.alpha)))
            }
        }
    }
}
