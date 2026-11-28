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
// the Paste item and the split, and the Maestro flow `composer-paste-image` pastes in the app.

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

@Test func imageItemsAttachAndTextItemsPaste() {
    let photo = NSItemProvider(item: Data() as NSData, typeIdentifier: UTType.png.identifier)
    let pageImage = NSItemProvider(item: Data() as NSData, typeIdentifier: UTType.jpeg.identifier)
    pageImage.registerObject("https://example.com/a.jpg" as NSString, visibility: .all)
    #expect(ImagePasteDelegate.isImage(photo))
    #expect(ImagePasteDelegate.isImage(pageImage), "a picture copied from a page, with its link")
    #expect(!ImagePasteDelegate.isImage(NSItemProvider(object: "hello" as NSString)))
    #expect(!ImagePasteDelegate.isImage(NSItemProvider(object: URL(string: "https://example.com")! as NSURL)))
}

private extension UIView {
    var firstTextView: UITextView? {
        if let view = self as? UITextView { return view }
        return subviews.lazy.compactMap(\.firstTextView).first
    }
}
