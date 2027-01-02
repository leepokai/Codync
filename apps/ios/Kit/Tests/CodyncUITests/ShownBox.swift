import SwiftUI
import Testing
import UIKit
@testable import CodyncKit
@testable import CodyncUI

/// A bot's message box on a phone's screen, or on the part of it a keyboard leaves.
@MainActor final class ShownBox {
    private let remote = FakeRemote(.ready(.relay))
    private let store: BotStore
    private let suite: String
    private let window: UIWindow
    private var rev: Int64 = 0
    private(set) var height: CGFloat = 0

    init(bot status: String, screen: CGSize = CGSize(width: 390, height: 640)) async throws {
        let (storage, suite) = context()
        self.suite = suite
        window = UIWindow(frame: CGRect(origin: .zero, size: screen))
        store = BotStore(computer: randomComputer("Mac"), storage: storage) { [remote] _ in remote }
        store.setActive(true)
        #expect(await until { await remote.subscribed })
        await bot(is: status)
    }

    deinit {
        MainActor.assumeIsolated {
            window.isHidden = true
            store.retire()
            UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
        }
    }

    var draft: String {
        get { store.composerDraft(for: "b1") }
        set { store.setComposerDraft(newValue, for: "b1") }
    }

    func bot(is status: String) async {
        await update(#""name":"Bot","status":"\#(status)""#)
    }

    /// The box is a group's, with these bots in it.
    func becomesRoom(of names: [String]) async {
        for name in names { await remote.emit(botEvent(name, name: name, rev: 1)) }
        await update(#""name":"Room","kind":"group","members":["\#(names.joined(separator: #"",""#))"]"#)
    }

    private func update(_ bot: String) async {
        rev += 1
        await remote.emit(#"{"type":"bot","bot":{"id":"b1","rev":\#(rev),"lastAt":\#(rev),\#(bot)}}"#)
        #expect(await until { self.store.bots["b1"]?.rev == self.rev })
    }

    func showChat(inCall: Bool = false, waiting: Int = 0, text: DynamicTypeSize = .large) {
        let queued = (0..<waiting).map {
            Entry(id: "q\($0)", seq: Int64($0), botId: "b1", rev: 1, kind: "user", turn: 1,
                  data: EntryData(text: "Waiting \($0)", status: "queued"), createdAt: 0, updatedAt: 0)
        }
        show(Composer(botId: "b1", replyingTo: .constant(nil), queued: queued, onCall: inCall ? nil : {}).dynamicTypeSize(text))
    }

    /// A new thread's, with a panel opened from it over it or not.
    func showNewThread(opening: BoxOpening = BoxOpening(), panel: Bool = false) {
        let start = ComposerStart(draftKey: "b1", ready: true, takesKeyboard: .constant(false), opening: opening) { _ in }
        show(Composer(botId: "b1", replyingTo: .constant(nil), start: start).holdsBox(panel, opening))
    }

    /// The words' field, from the screen's left to its right.
    var words: ClosedRange<CGFloat>? {
        window.layoutIfNeeded()
        return window.firstTextView.map { field in
            let place = field.convert(field.bounds, to: window)
            return place.minX...place.maxX
        }
    }

    var typed: String? { window.firstTextView?.text }
    var writes: Bool { window.firstTextView?.isFirstResponder == true }

    func takesKeyboard(_ takes: Bool) {
        _ = takes ? window.firstTextView?.becomeFirstResponder() : window.firstTextView?.resignFirstResponder()
    }

    func showArtifact(draft: String) {
        let artifact = Artifact(id: "a1", botId: "b1", title: "Weekly report", size: 1, sha256: "", createdAt: 1, updatedAt: 1,
                                entryId: "e9")
        store.setComposerDraft(draft, for: BotStore.artifactDraftKey(artifact))
        show(ArtifactMessage(botId: "b1", artifact: artifact, drafted: true))
    }

    /// At the end of a page, as in the app. In the same place each time, so a box shown again is the one that was there, changed.
    private func show(_ box: some View) {
        let measured = box.onGeometryChange(for: CGFloat.self) { $0.size.height.rounded() } action: { [weak self] in self?.height = $0 }
        let view = AnyView(Color.clear.safeAreaInset(edge: .bottom, spacing: 0) { measured }.environment(store))
        if let shown = window.rootViewController as? UIHostingController<AnyView> {
            shown.rootView = view
        } else {
            window.rootViewController = UIHostingController(rootView: view)
            window.makeKeyAndVisible()
        }
    }

    /// Its field, once that holds the draft.
    func field() async -> UITextView? {
        await until { self.window.firstTextView?.text == self.draft } ? window.firstTextView : nil
    }

    /// Waits until nothing of it moves any more.
    func settles() async { _ = await Picture.settled(of: window) }

    /// Where the row under its text draws its buttons: circles, and as round ones that are longer.
    var buttons: [CGRect] {
        window.layoutIfNeeded()
        return window.layer.shapes(asRoundAs: 17, in: window.layer)
    }
}

private extension CALayer {
    func shapes(asRoundAs radius: CGFloat, in window: CALayer) -> [CGRect] {
        (cornerRadius == radius ? [convert(bounds, to: window)] : [])
            + (sublayers ?? []).flatMap { $0.shapes(asRoundAs: radius, in: window) }
    }
}
