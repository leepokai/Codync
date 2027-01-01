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
    enum Arranged: CaseIterable { case alone, atEnd, underCapsule }
    var arranged = Arranged.alone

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

    func showArtifact(draft: String) {
        let artifact = Artifact(id: "a1", botId: "b1", title: "Weekly report", size: 1, sha256: "", createdAt: 1, updatedAt: 1,
                                entryId: "e9")
        store.setComposerDraft(draft, for: BotStore.artifactDraftKey(artifact))
        show(ArtifactMessage(botId: "b1", artifact: artifact, drafted: true))
    }

    /// In the same place each time, so a box shown again is the one that was there, changed.
    private func show(_ box: some View) {
        let placed = switch arranged {
        case .alone: AnyView(box)
        case .atEnd: AnyView(Color.clear.safeAreaInset(edge: .bottom, spacing: 0) { box })
        case .underCapsule: AnyView(Color.clear.safeAreaInset(edge: .bottom) {
            VStack(spacing: 6) { Color.blue.frame(height: 54); VStack(spacing: 6) { box } }
        })
        }
        let view = AnyView(placed.environment(store))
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

    func tell(_ what: String, picture: String) {
        window.layoutIfNeeded()
        func say(_ rect: CGRect) -> String { String(format: "%.1f…%.1f (%.1f)", rect.minY, rect.maxY, rect.height) }
        print("PROBE == \(what): window \(window.bounds.size) safe \(window.safeAreaInsets) root \(say(window.rootViewController?.view.frame ?? .null))")
        func walk(_ view: UIView) {
            if let scroll = view as? UIScrollView {
                let caret = (scroll as? UITextView).flatMap { field in field.selectedTextRange.map { say(field.convert(field.caretRect(for: $0.end), to: nil)) } }
                print("PROBE    \(type(of: view)) \(say(view.convert(view.bounds, to: nil))) content \(scroll.contentSize.height) at \(scroll.contentOffset.y) caret \(caret ?? "-") font \((scroll as? UITextView)?.font?.pointSize ?? 0)")
            }
            view.subviews.forEach(walk)
        }
        walk(window)
        print("PROBE    buttons", buttons.map(say).joined(separator: " | "))
        let image = UIGraphicsImageRenderer(bounds: window.bounds).image { _ in window.drawHierarchy(in: window.bounds, afterScreenUpdates: true) }
        try? FileManager.default.createDirectory(atPath: "/tmp/kit-pictures", withIntermediateDirectories: true)
        try? image.pngData()?.write(to: URL(fileURLWithPath: "/tmp/kit-pictures/\(picture).png"))
    }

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
