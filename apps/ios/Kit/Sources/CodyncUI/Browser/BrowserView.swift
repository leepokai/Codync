import CodyncKit
import SwiftUI

/// A bot's own browser in a sheet: the tab of chat or thread `id` as the bot works in it, and the user's touches and keys in
/// it once they take over. Closing the sheet gives it back.
struct BrowserView: View {
    let id: String
    let name: String
    var watching = false
    @Environment(BotStore.self) private var model
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.scenePhase) private var scenePhase
    @State private var session: BrowserSession?
    @State private var keyboard = false
    @State private var zoomed = false
    /// Closing gives the browser back: the user has it, or asked for it and the computer hasn't answered yet.
    @State private var givesBack = false

    private var frame: BrowserFrame? { session?.frame }
    private var isOpen: Bool { frame?.open == true }
    private var control: BrowserState.Control { frame?.control ?? .bot }
    private var mine: Bool { isOpen && control == .user && model.browserGrants[id] != nil }

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Browser") {
                if isOpen && !watching { IconButton("Close the browser", systemImage: "power") { model.stopBrowser(id) } }
            }
            BrowserBar(url: frame?.url ?? "", mine: mine, focused: { keyboard = false }) { session?.send([$0]) }
            stage
            if frame?.open != false { footer }
        }
        .background(Palette.background)
        .interactiveDismissDisabled(mine || zoomed)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: mine)
        .animation(Motion.reduced(Motion.layout, reduceMotion), value: isOpen)
        .animation(Motion.reduced(Motion.fade, reduceMotion), value: frame?.dialog)
        .tracked(.screenViewed(.ownBrowser))
        // In the background nobody looks; the user keeps the browser, and has it back in front.
        .task(id: scenePhase == .background) {
            guard scenePhase != .background else { return }
            let watching = session ?? BrowserSession(id, model: model)
            session = watching
            await watching.watch()
        }
        .onChange(of: mine) { if !mine { keyboard = false } }
        // Also before the first picture: opening the browser takes it over.
        .onChange(of: control, initial: true) { givesBack = !watching && model.browserGrants[id] != nil }
        .onDisappear { if givesBack { model.controlBrowser(id, take: false) } }
    }

    private var stage: some View {
        ZStack {
            Palette.surface
            if let session, session.picture != nil, isOpen {
                BrowserCanvas(session: session, interactive: mine && frame?.dialog == nil, keyboard: keyboard, zoomed: $zoomed)
                    .accessibilityElement()
                    .accessibilityLabel(L10n.tr("The page in the browser"))
                    .accessibilityIdentifier("browser-page")
            } else if frame?.open == false {
                Text(L10n.tr("The browser is closed.")).font(.callout).foregroundStyle(Palette.secondary)
            } else if frame?.dialog == nil {
                Spinner(size: 18).accessibilityLabel(L10n.tr("Loading"))
            }
            if isOpen, let question = frame?.dialog {
                BrowserQuestion(question: question, mine: mine) { session?.send([$0]) }
                    .id(question.text)
                    .transition(.opacity)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .clipShape(RoundedRectangle(cornerRadius: Radius.m, style: .continuous))
        .padding(.horizontal, Space.s12)
        .padding(.vertical, Space.s8)
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: Space.s8) {
            if let note = session?.error ?? (session?.lost == true ? "The connection to the browser was lost. Trying again…" : nil) {
                Text(L10n.tr(note)).font(.footnote).foregroundStyle(Palette.danger)
            }
            if !watching || frame?.instance != nil {
                Text(control.note(name))
                    .font(.footnote)
                    .foregroundStyle(Palette.secondary)
                    .fixedSize(horizontal: false, vertical: true)
                HStack(spacing: Space.s8) {
                    if mine {
                        IconButton(keyboard ? "Hide keyboard" : "Keyboard", systemImage: keyboard ? "keyboard.chevron.compact.down" : "keyboard") { keyboard.toggle() }
                        IconButton("Next field", systemImage: "arrow.right.to.line") { session?.send([.key("Tab", shift: false)]) }
                    }
                    Spacer(minLength: Space.s8)
                    Button(L10n.tr(mine ? "Hand back" : "Take over")) {
                        if !mine && !watching { givesBack = true }
                        model.controlBrowser(id, take: !mine, instance: frame?.instance)
                    }
                        .buttonStyle(.primary)
                        .disabled(!isOpen || (control == .elsewhere && model.interruptedBrowsers[id] == nil))
                }
            }
        }
        .padding(.horizontal, Space.s16)
        .padding(.bottom, Space.s8)
    }
}

/// Where the tab is; an address to type and the ways around while the user has it.
private struct BrowserBar: View {
    let url: String
    let mine: Bool
    /// The address has the keyboard now.
    let focused: () -> Void
    let send: (BrowserInput) -> Void
    /// What the user types; the bar follows the page while the field isn't in use.
    @State private var typed = ""
    @FocusState private var typing: Bool

    var body: some View {
        HStack(spacing: Space.s4) {
            Group {
                IconButton("Back", systemImage: "chevron.left") { send(.back) }
                IconButton("Forward", systemImage: "chevron.right") { send(.forward) }
                IconButton("Refresh", systemImage: "arrow.clockwise") { send(.reload) }
            }
            .disabled(!mine)
            TextField(L10n.tr("Web address"), text: typing ? $typed : .constant(url))
                .focused($typing)
                .textFieldStyle(.plain)
                .font(.subheadline)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .submitLabel(.go)
                .onSubmit {
                    let address = typed.trimmingCharacters(in: .whitespaces)
                    if !address.isEmpty { send(.go(address)) }
                }
                .disabled(!mine)
                .padding(.horizontal, Space.s14)
                .frame(minHeight: 36)
                .background(Palette.surface, in: Capsule())
        }
        .padding(.horizontal, Space.s12)
        .onChange(of: typing) {
            guard typing else { return }
            typed = url
            focused()
        }
    }
}

/// A question the page put over itself, which its picture doesn't show.
private struct BrowserQuestion: View {
    let question: BrowserFrame.Question
    let mine: Bool
    let send: (BrowserInput) -> Void
    @State private var answer = ""

    private func reply(_ accept: Bool) { send(.dialog(accept: accept, text: question.kind == "prompt" ? answer : nil)) }

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s12) {
            Text(L10n.tr("The page asks")).font(.footnote).foregroundStyle(Palette.secondary)
            Text(verbatim: question.text).font(.body).foregroundStyle(Palette.text)
            if question.kind == "prompt" {
                TextField(L10n.tr("Answer"), text: $answer).fieldBox()
            }
            HStack(spacing: Space.s8) {
                Spacer(minLength: 0)
                if question.kind != "alert" { Button(L10n.tr("Cancel")) { reply(false) }.buttonStyle(.secondary) }
                Button(L10n.tr("OK")) { reply(true) }.buttonStyle(.primary)
            }
        }
        .disabled(!mine)
        .padding(Space.s16)
        .background(Palette.background, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
        // A page is often as white as the card.
        .shadow(color: Palette.shadow, radius: 12, y: 4)
        .padding(Space.s24)
    }
}
