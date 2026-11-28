import SwiftUI
import Testing
import UIKit
import UniformTypeIdentifiers
@testable import CodyncUI

/// The composer's field, as `Composer` builds it: a vertical `TextField` whose own Paste attaches images.
@MainActor @Observable private final class PasteProbe {
    var text = ""
    var attached: [NSItemProvider] = []
    var takesFiles = true
}

private struct ProbeField: View {
    @Bindable var probe: PasteProbe

    var body: some View {
        TextField("Ask", text: $probe.text, axis: .vertical)
            .pastesImages(probe.takesFiles ? { probe.attached += $0 } : nil)
    }
}

@MainActor private func hostedField(_ probe: PasteProbe) async throws -> (UIWindow, UITextView) {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 640))
    window.rootViewController = UIHostingController(rootView: ProbeField(probe: probe))
    window.makeKeyAndVisible()
    let textView = try #require(try await eventually { window.firstTextView })
    textView.becomeFirstResponder()
    return (window, textView)
}

/// Waits a little for UIKit and SwiftUI to settle.
@MainActor private func eventually<T>(_ value: () -> T?) async throws -> T? {
    for _ in 0..<40 {
        if let found = value() { return found }
        try await Task.sleep(for: .milliseconds(50))
    }
    return nil
}

private let paste = #selector(UIResponderStandardEditActions.paste(_:))

private func picture() -> UIImage {
    UIGraphicsImageRenderer(size: CGSize(width: 8, height: 8)).image { context in
        UIColor.orange.setFill()
        context.fill(CGRect(x: 0, y: 0, width: 8, height: 8))
    }
}

// The paste itself needs a person's tap: xctest isn't allowed to read the clipboard (PBErrorDomain 13), so these check
// the Paste item, the routing tests below hand the delegate stub items, and the Maestro flow `composer-paste-image`
// pastes in the app.

/// Both use the one system clipboard, so they take turns.
@MainActor @Suite(.serialized) struct ComposerPasteItemTests {
    @Test func pasteShowsInTheFieldWithOnlyAnImageCopied() async throws {
        let probe = PasteProbe()
        let (window, textView) = try await hostedField(probe)
        defer { window.isHidden = true }
        UIPasteboard.general.image = picture()
        #expect(try await eventually { textView.canPerformAction(paste, withSender: nil) ? true : nil } == true)

        UIPasteboard.general.string = "hello"
        #expect(try await eventually { textView.allowsEditingTextAttributes ? nil : true } == true, "rich text only for an image")
        #expect(textView.canPerformAction(paste, withSender: nil), "text pastes as before")
    }

    @Test func aFieldThatTakesNoFilesOffersNoPasteForAnImage() async throws {
        let probe = PasteProbe()
        probe.takesFiles = false
        let (window, textView) = try await hostedField(probe)
        defer { window.isHidden = true }
        _ = try await eventually { textView.pasteDelegate == nil ? nil : true }

        UIPasteboard.general.image = picture()
        try await Task.sleep(for: .milliseconds(200))
        #expect(!textView.canPerformAction(paste, withSender: nil))
        #expect(!textView.allowsEditingTextAttributes)
    }
}

private func image() -> NSItemProvider { NSItemProvider(item: Data() as NSData, typeIdentifier: UTType.png.identifier) }
private func text(_ string: String) -> NSItemProvider { NSItemProvider(object: string as NSString) }

@Test func imageItemsAttachAndTextItemsPaste() {
    let pageImage = NSItemProvider(item: Data() as NSData, typeIdentifier: UTType.jpeg.identifier)
    pageImage.registerDataRepresentation(forTypeIdentifier: UTType.url.identifier, visibility: .all) { load in
        load(Data("https://example.com/a.jpg".utf8), nil)
        return nil
    }
    let cells = image()
    cells.registerObject("1\t2" as NSString, visibility: .all)
    #expect(ImagePasteDelegate.attaches(image()))
    #expect(ImagePasteDelegate.attaches(pageImage), "a picture copied from a page, with its link")
    #expect(!ImagePasteDelegate.attaches(cells), "spreadsheet cells, with a rendering of themselves, paste as text")
    #expect(!ImagePasteDelegate.attaches(text("hello")))
    #expect(!ImagePasteDelegate.attaches(NSItemProvider(object: URL(string: "https://example.com")! as NSURL)))
}

/// Lets main-actor work queued by the paste run.
@MainActor private func settle() async {
    for _ in 0..<10 { await Task.yield() }
}

/// One clipboard item as UIKit hands it to the paste delegate, recording which result it got.
@MainActor private final class PasteItemStub: NSObject, UITextPasteItem {
    enum Result { case nothing, standard }
    let itemProvider: NSItemProvider
    let localObject: Any? = nil
    let defaultAttributes: [NSAttributedString.Key: Any] = [:]
    private(set) var result: Result?

    init(_ provider: NSItemProvider) { itemProvider = provider }

    func setResult(string: String) {}
    func setResult(attributedString: NSAttributedString) {}
    func setResult(attachment textAttachment: NSTextAttachment) {}
    func setNoResult() { result = .nothing }
    func setDefaultResult() { result = .standard }
}

/// The paste routing, without the clipboard: images go to the attachments in one batch, text pastes as before.
@MainActor struct ComposerPasteRoutingTests {
    private let field = UITextView()

    private func paste(_ items: [PasteItemStub], into delegate: ImagePasteDelegate) {
        for item in items { delegate.textPasteConfigurationSupporting(field, transform: item) }
    }

    @Test func imagesOfOnePasteAttachTogetherInOrder() async {
        let delegate = ImagePasteDelegate()
        var batches: [[NSItemProvider]] = []
        delegate.attach = { batches.append($0) }
        let items = [PasteItemStub(image()), PasteItemStub(text("caption")), PasteItemStub(image())]
        paste(items, into: delegate)
        #expect(batches.isEmpty, "not one at a time")
        await settle()
        #expect(batches.count == 1)
        #expect(batches.first?.map(ObjectIdentifier.init) == [items[0], items[2]].map { ObjectIdentifier($0.itemProvider) })
        #expect(items.map(\.result) == [.nothing, .standard, .nothing], "the text still pastes")
    }

    @Test func combiningAttachesTheImagesAndKeepsTextPlain() async throws {
        let delegate = ImagePasteDelegate()
        var batches: [[NSItemProvider]] = []
        delegate.attach = { batches.append($0) }
        paste([PasteItemStub(image()), PasteItemStub(image())], into: delegate)
        let range = try #require(field.textRange(from: field.beginningOfDocument, to: field.endOfDocument))
        let styled = NSAttributedString(string: "hi", attributes: [.font: UIFont.boldSystemFont(ofSize: 30)])
        let combined = delegate.textPasteConfigurationSupporting(field, combineItemAttributedStrings: [styled, NSAttributedString(string: " there")],
                                                                 for: range)
        #expect(batches.map(\.count) == [2])
        #expect(combined.string == "hi there")
        #expect(combined.attribute(.font, at: 0, effectiveRange: nil) as? UIFont != UIFont.boldSystemFont(ofSize: 30))
        await settle()
        #expect(batches.count == 1, "attached once")
    }

    @Test func textOnlyPastesAsBefore() async {
        let delegate = ImagePasteDelegate()
        var batches: [[NSItemProvider]] = []
        delegate.attach = { batches.append($0) }
        let item = PasteItemStub(text("hello"))
        paste([item], into: delegate)
        await settle()
        #expect(item.result == .standard)
        #expect(batches.isEmpty)
    }

    @Test func aBoxThatTakesNoFilesPastesImagesAsBefore() async {
        let item = PasteItemStub(image())
        paste([item], into: ImagePasteDelegate())
        await settle()
        #expect(item.result == .standard)
    }
}

private extension UIView {
    var firstTextView: UITextView? {
        if let view = self as? UITextView { return view }
        return subviews.lazy.compactMap(\.firstTextView).first
    }
}
