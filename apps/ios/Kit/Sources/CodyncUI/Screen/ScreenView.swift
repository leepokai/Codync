import CodyncKit
import SwiftUI
import UIKit

/// The computer's screen, full screen on the phone. Opened from the roster (to use
/// the computer) or from a bot's live chip (to watch it work, then take over).
public struct ScreenView: View {
    @Environment(BotStore.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    /// Animated close from the presenting layer (`.codyncOverlay`'s `close`); falls back to `dismiss`.
    private let close: (() -> Void)?

    @State private var session: ScreenSession?
    @State private var display: ScreenDisplay?
    @State private var interactive = false
    @State private var mode: TouchMode = .trackpad
    @State private var keyboard = false
    @State private var armed: [String] = []
    @State private var zoomed = false
    @State private var resetToken = 0
    @State private var tookOver = false
    /// Whether the user wants the controls: at first unless watching a bot (look first; otherwise take
    /// the screen, bots may still look), then what they last chose.
    @State private var wanted: Bool
    @State private var portrait = false
    @State private var pause = ScreenPause(.remoteScreen, state: .watching)

    /// `watching`: the bot being watched, when opened from its chat.
    public init(watching: String? = nil, close: (() -> Void)? = nil) {
        self.close = close
        _wanted = State(initialValue: watching == nil)
    }

    private var screen: ScreenState? { model.screen }
    /// Who is using the computer: a bot here, or another computer's ("lead on laptop").
    private var agentName: String? { screen?.agentShown { model.bots[$0]?.name } }
    /// The idle pause counts while the picture is live and the app in front.
    private var idleCounts: Bool { session?.phase == .live && scenePhase == .active }
    /// The key row, shown with the keyboard while in control.
    private var keysShown: Bool { keyboard && interactive }

    public var body: some View {
        ZStack {
            // Orientation from the whole window: the view itself shrinks with the keyboard, which on a small
            // phone would read as landscape.
            Palette.black.ignoresSafeArea()
                .onGeometryChange(for: Bool.self) { $0.size.height > $0.size.width } action: { portrait = $0 }
            if let session, let display, screen?.available == true {
                ScreenCanvasView(session: session, display: display, mode: mode, interactive: interactive,
                                 keyboard: keyboard, armed: $armed, zoomed: $zoomed, resetToken: resetToken)
                    // Portrait with the keys up: the screen fits above them and the keyboard. Otherwise it
                    // fills the window; in landscape the keys and keyboard overlay it, since shrinking there
                    // would leave the screen too small.
                    .ignoresSafeArea(.container, edges: portrait && keysShown ? [] : .all)
                    .ignoresSafeArea(portrait ? [] : .keyboard)
                status(session)
            } else if ScreenNotice(model) == nil, let prompt = ScreenNotice(pause) {
                prompt
            } else {
                unavailable
            }
        }
        .overlay(alignment: .top) { topBar }
        .safeAreaInset(edge: .bottom) {
            if keysShown {
                ModifierBar(armed: $armed) { session?.send(["type": "key", "key": $0, "modifiers": armed]); armed = [] }
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .statusBarHidden()
        .persistentSystemOverlays(.hidden)
        .preferredColorScheme(.dark)
        .tracked(.screenViewed(.remoteScreen))
        .onAppear {
            OrientationLock.viewerAppeared()
            start()
        }
        .onDisappear {
            stop()
            OrientationLock.viewerDisappeared()
        }
        .onChange(of: screen?.available) { _, available in
            if available == true, session == nil { start() }
        }
        // Paused after a while live with nobody touching the app (the count starts over back from the background);
        // tapping continues in a new session, with the user's choice of control.
        .task(id: idleCounts) { if idleCounts { await pause.pauseWhenIdle() } }
        .onChange(of: pause.state) { _, state in
            if state == .watching { start() } else { stop() }
        }
        // Control comes and goes with the computer (a restarted helper, its permission): the user's
        // choice comes back with it.
        .onChange(of: screen?.input) {
            setInteractive(session != nil && wanted)
        }
        // Back live after a failure or a long outage, the host may have handed control back to the bots when this
        // phone's last session went: ask again.
        .onChange(of: session?.phase == .live) { _, live in
            if live, tookOver, screen?.userControl == false { model.screenTakeover(true) }
        }
    }

    // MARK: lifecycle

    /// Also runs when the screen becomes available after opening, so it leaves orientation alone.
    private func start() {
        guard session == nil, pause.state == .watching, let client = model.client, let screen, screen.available,
              let d = display ?? screen.mainDisplay else { return }
        display = d
        let s = ScreenSession(client: client, display: d)
        session = s
        Task { await s.start() }
        setInteractive(wanted)
    }

    private func stop() {
        session?.close()
        session = nil
        if tookOver { model.screenTakeover(false) }
        tookOver = false
        interactive = false
        keyboard = false
    }

    private func setInteractive(_ on: Bool) {
        let allowed = on && screen?.input == true
        interactive = allowed
        if allowed != tookOver {
            tookOver = allowed
            model.screenTakeover(allowed)
        }
        if !allowed { keyboard = false }
    }

    // MARK: chrome

    private var topBar: some View {
        HStack(spacing: Space.s8) {
            OverlayButton("Close", "xmark") { if let close { close() } else { dismiss() } }
            if let agentName, !interactive {
                AgentAtScreen(name: agentName).transition(.opacity)
            }
            Spacer()
            // Allow an explicit rotation even when the user has enabled iOS rotation lock.
            OverlayButton("Rotate", "rotate.right") { OrientationLock.toggle() }
            if session != nil {
                if interactive {
                    OverlayButton(keyboard ? "Hide keyboard" : "Keyboard", keyboard ? "keyboard.chevron.compact.down" : "keyboard") { animate { keyboard.toggle() } }
                    OverlayButton(mode == .trackpad ? "Touch mode: trackpad" : "Touch mode: direct", mode == .trackpad ? "rectangle.and.hand.point.up.left" : "hand.point.up.left") {
                        animate { mode = mode == .trackpad ? .direct : .trackpad }
                    }
                    clipboardMenu
                }
                if zoomed {
                    OverlayButton("Fit screen", "arrow.down.right.and.arrow.up.left") { animate { resetToken += 1 } }
                }
                if let displays = screen?.displays, displays.count > 1 {
                    DropdownMenu {
                        displays.map { d in
                            MenuItem(d.name, icon: "display", selected: d.id == display?.id) {
                                display = d
                                session?.switchDisplay(d)
                                resetToken += 1
                            }
                        }
                    } label: { IconLabel("Displays", "display.2") }
                }
                OverlayButton(interactive ? "Hand back to bots" : "Take over", interactive ? "hand.raised.slash" : "hand.raised") {
                    animate {
                        wanted = !interactive
                        setInteractive(wanted)
                    }
                }
                .disabled(screen?.input != true)
            }
        }
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: zoomed)
        .padding(.horizontal, Space.s12)
        .padding(.top, Space.s6)
    }

    private func animate(_ change: () -> Void) {
        withAnimation(Motion.reduced(Motion.layout, reduceMotion), change)
    }

    private var clipboardMenu: some View {
        // MenuItem has no disabled state: unavailable actions are left out instead.
        DropdownMenu {
            var items: [MenuItem] = []
            if UIPasteboard.general.hasStrings {
                items.append(MenuItem("Send my clipboard", icon: "arrow.up.doc.on.clipboard") {
                    if let text = UIPasteboard.general.string { session?.pushClipboard(text) }
                })
            }
            if session?.remoteClipboard != nil {
                items.append(MenuItem("Copy from computer", icon: "arrow.down.doc.on.clipboard") {
                    if let text = session?.takeRemoteClipboard() { UIPasteboard.general.string = text }
                })
            }
            return items
        } label: {
            IconLabel("Clipboard", session?.remoteClipboard == nil ? "doc.on.clipboard" : "doc.on.clipboard.fill")
        }
    }

    @ViewBuilder private func status(_ session: ScreenSession) -> some View {
        if let notice = ScreenNotice(session) {
            notice
        } else if screen?.input != true {
            Text(L10n.tr("View only. To allow control, open Codync → Settings → Computer access on the computer."))
                .font(.caption).padding(Space.s12)
                .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Radius.m))
                .frame(maxHeight: .infinity, alignment: .bottom).padding(.bottom, Space.s24)
        } else if let error = session.lastError {
            Text(L10n.tr(error))
                .font(.caption)
                .padding(Space.s8)
                .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Radius.s))
                .frame(maxHeight: .infinity, alignment: .bottom)
                .padding(.bottom, Space.s24)
        }
    }

    private var unavailable: some View {
        ScreenNotice(model) ?? ScreenNotice(icon: "lock.display", text: screen?.accessGuidance ?? "")
    }
}

private struct OverlayButton: View {
    let label: String
    let icon: String
    let action: () -> Void

    init(_ label: String, _ icon: String, action: @escaping () -> Void) {
        self.label = label
        self.icon = icon
        self.action = action
    }

    var body: some View {
        Button(action: action) { IconLabel(label, icon) }
            .buttonStyle(PressScale())
    }
}

private struct IconLabel: View {
    let label: String
    let icon: String

    init(_ label: String, _ icon: String) {
        self.label = label
        self.icon = icon
    }

    var body: some View {
        Image(systemName: icon)
            .font(.system(size: 15, weight: .semibold))
            .frame(width: 36, height: 36)
            .background(.ultraThinMaterial, in: Circle())
            .foregroundStyle(Palette.white)
            .accessibilityLabel(L10n.tr(label))
    }
}

/// Keys the iOS keyboard lacks. Modifiers arm for the next key or click.
private struct ModifierBar: View {
    @Binding var armed: [String]
    let press: (String) -> Void

    private static let modifiers = [("cmd", "command"), ("option", "option"), ("ctrl", "control"), ("shift", "shift")]
    private static let keys = [("escape", "escape"), ("tab", "arrow.right.to.line"), ("left", "arrow.left"), ("up", "arrow.up"), ("down", "arrow.down"), ("right", "arrow.right")]
    /// The keys that say nothing, for VoiceOver.
    private static let arrows = ["left": "Left arrow", "up": "Up arrow", "down": "Down arrow", "right": "Right arrow"]

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: Space.s6) {
                ForEach(Self.modifiers, id: \.0) { name, icon in
                    let on = armed.contains(name)
                    Button {
                        withAnimation(Motion.hover) {
                            if on { armed.removeAll { $0 == name } } else { armed.append(name) }
                        }
                    } label: {
                        Image(systemName: icon).fixedTextSize().frame(width: 40, height: 34)
                            .background(on ? Palette.accentFill : Palette.fieldStrong, in: RoundedRectangle(cornerRadius: Radius.xs))
                            .foregroundStyle(on ? Palette.onAccent : Palette.text)
                    }
                    .buttonStyle(PressScale())
                    .accessibilityLabel(name)
                    .accessibilityAddTraits(on ? .isSelected : [])
                }
                Rectangle().fill(Palette.border).frame(width: 0.5, height: 24)
                ForEach(Self.keys, id: \.0) { name, icon in
                    Button { press(name) } label: {
                        Image(systemName: icon).fixedTextSize().frame(width: 40, height: 34)
                            .background(Palette.fieldStrong, in: RoundedRectangle(cornerRadius: Radius.xs))
                            .foregroundStyle(Palette.text)
                    }
                    .buttonStyle(PressScale())
                    .accessibilityLabel(Self.arrows[name].map { L10n.tr($0) } ?? name)
                }
            }
            .padding(.horizontal, Space.s12)
            .padding(.vertical, Space.s6)
        }
        .background(Palette.black)
    }
}

/// iPhone is portrait-only except while the screen viewer is open. The app delegate
/// answers `supportedInterfaceOrientationsFor` with `OrientationLock.mask`.
@MainActor
public enum OrientationLock {
    public static var mask: UIInterfaceOrientationMask = UIDevice.current.userInterfaceIdiom == .pad ? .all : .portrait
    /// Open viewers: a viewer replaced in place (`.id` change) may appear before the old one disappears.
    private static var viewers = 0
    /// The delayed rotate from the last open or close; a newer request or a rotate tap cancels it.
    private static var pending: Task<Void, Never>?

    /// Allow rotation while viewing, leaving the initial direction and rotation lock to iOS.
    static func viewerAppeared() {
        viewers += 1
        if viewers == 1 { set(.allButUpsideDown) }
    }

    /// The last viewer to close brings the app back to portrait.
    static func viewerDisappeared() {
        viewers = max(0, viewers - 1)
        if viewers == 0 { set(.portrait, prefer: .portrait) }
    }

    private static func set(_ newMask: UIInterfaceOrientationMask, prefer: UIInterfaceOrientationMask? = nil) {
        guard UIDevice.current.userInterfaceIdiom == .phone else { return }
        mask = newMask
        pending?.cancel()
        // Once the overlay is up, let UIKit reevaluate the device's current orientation.
        pending = Task { @MainActor in
            guard (try? await Task.sleep(for: .milliseconds(100))) != nil else { return }
            let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
            scenes.forEach(reloadMask)
            guard let prefer else { return }
            guard (try? await Task.sleep(for: .milliseconds(150))) != nil else { return }
            // Best effort: turning the phone always works once the mask allows it.
            for scene in scenes { scene.requestGeometryUpdate(.iOS(interfaceOrientations: prefer)) }
        }
    }

    /// Flip between portrait and landscape inside the screen viewer. A programmatic request
    /// works with iOS rotation lock on; the phone keeps it until it is physically turned.
    static func toggle() {
        guard UIDevice.current.userInterfaceIdiom == .phone, viewers > 0 else { return }
        pending?.cancel()
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first else { return }
        reloadMask(scene)
        let bounds = scene.coordinateSpace.bounds
        scene.requestGeometryUpdate(.iOS(interfaceOrientations: bounds.width > bounds.height ? .portrait : .landscapeRight))
    }

    /// Every controller in the presentation chain re-reads `mask`.
    private static func reloadMask(_ scene: UIWindowScene) {
        var vc = scene.keyWindow?.rootViewController
        while let current = vc {
            current.setNeedsUpdateOfSupportedInterfaceOrientations()
            vc = current.presentedViewController
        }
    }
}
