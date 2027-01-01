import SwiftUI
import UIKit

// How a SwiftUI text field of up to eight lines scrolls to the line being typed when it is given less room.

nonisolated(unsafe) var mode = 0
let modes = ["nothing", "layout: rect", "layout: offset", "layout: later rect", "layout: later offset", "layout: range", "layout: later range"]

final class Keeper: UIView {
    var calls = 0
    override init(frame: CGRect) { super.init(frame: frame); autoresizingMask = [.flexibleWidth, .flexibleHeight]; isUserInteractionEnabled = false }
    required init?(coder: NSCoder) { nil }
    override func layoutSubviews() {
        super.layoutSubviews()
        calls += 1
        guard let field = superview as? UITextView, field.isFirstResponder, let end = field.selectedTextRange?.end else { return }
        switch mode {
        case 1: field.scrollRectToVisible(field.caretRect(for: end), animated: false)
        case 2: field.setContentOffset(CGPoint(x: 0, y: max(0, field.caretRect(for: end).maxY - field.bounds.height)), animated: false)
        case 3: DispatchQueue.main.async { field.scrollRectToVisible(field.caretRect(for: end), animated: false) }
        case 4: DispatchQueue.main.async { field.setContentOffset(CGPoint(x: 0, y: max(0, field.caretRect(for: end).maxY - field.bounds.height)), animated: false) }
        case 5: field.scrollRangeToVisible(field.selectedRange)
        case 6: DispatchQueue.main.async { field.scrollRangeToVisible(field.selectedRange) }
        default: break
        }
    }
}

@Observable @MainActor final class Box {
    var height: CGFloat = 220
    var text = (1...8).map { "Line \($0) of what it should do" }.joined(separator: "\n")
    var selection: TextSelection?
}

struct Stage: View {
    @State var box = Box()
    var body: some View {
        VStack(spacing: 0) {
            Color.clear
            VStack(spacing: 4) {
                TextField("Ask", text: $box.text, selection: $box.selection, axis: .vertical)
                    .lineLimit(1...8).font(.body).textFieldStyle(.plain)
                    .padding(.horizontal, 10)
                Color.blue.frame(height: 34)
            }
            .frame(maxHeight: box.height)
            .background(Color.gray.opacity(0.2))
        }
        .task { await run(box) }
    }
}

@MainActor var window: UIWindow? { UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first(where: \.isKeyWindow) }

extension UIView { func all<T: UIView>(_ t: T.Type) -> [T] { subviews.flatMap { [$0 as? T].compactMap { $0 } + $0.all(t) } } }

@MainActor func say(_ what: String, _ field: UITextView, _ keeper: Keeper?) {
    let end = field.selectedTextRange!.end
    let caret = field.caretRect(for: end)
    print(String(format: "PROBE %@ height %.1f content %.1f at %.1f shows caret %@ scrolls %@ calls %d inset %@ container %@", what, field.bounds.height, field.contentSize.height, field.contentOffset.y,
                 caret.maxY - field.contentOffset.y <= field.bounds.height + 2 && caret.minY >= field.contentOffset.y - 2 ? "yes" : "NO", field.isScrollEnabled ? "yes" : "no", keeper?.calls ?? -1,
                 "\(field.adjustedContentInset.top),\(field.adjustedContentInset.bottom)", "\(field.textContainerInset.top),\(field.textContainerInset.bottom)"))
}

@MainActor func run(_ box: Box) async {
    try? await Task.sleep(for: .seconds(2))
    guard let field = window?.all(UITextView.self).first else { print("PROBE no field"); print("PROBE done"); return }
    var line: [String] = []
    var type: AnyClass? = Swift.type(of: field)
    while let t = type, t != UIScrollView.self { line.append("\(t)"); type = t.superclass() }
    print("PROBE field is", line.joined(separator: " < "), "iOS", UIDevice.current.systemVersion)
    field.becomeFirstResponder()
    try? await Task.sleep(for: .seconds(2))
    let keeper = Keeper(frame: field.bounds)
    field.addSubview(keeper)
    for (number, name) in modes.enumerated() {
        mode = 0
        box.height = 220
        try? await Task.sleep(for: .milliseconds(700))
        field.selectedRange = NSRange(location: box.text.utf16.count, length: 0)
        field.setContentOffset(.zero, animated: false)
        try? await Task.sleep(for: .milliseconds(200))
        say("[\(name)] before", field, keeper)
        mode = number
        withAnimation(.spring(duration: 0.3, bounce: 0)) { box.height = 90 }
        for step in 1...6 { try? await Task.sleep(for: .milliseconds(100)); say("[\(name)] +\(step)00", field, keeper) }
        // By hand, once all is still.
        field.scrollRectToVisible(field.caretRect(for: field.selectedTextRange!.end), animated: false)
        say("[\(name)] then by hand", field, keeper)
        try? await Task.sleep(for: .milliseconds(300))
        say("[\(name)] and after that", field, keeper)
        field.setContentOffset(CGPoint(x: 0, y: 60), animated: false)
        say("[\(name)] offset by hand", field, keeper)
        try? await Task.sleep(for: .milliseconds(300))
        say("[\(name)] and after that", field, keeper)
        // Typing in the squeezed field.
        field.insertText("x")
        try? await Task.sleep(for: .milliseconds(300))
        say("[\(name)] a letter typed", field, keeper)
        field.deleteBackward()
    }
    print("PROBE done")
}

@main struct ProbeApp: App { var body: some Scene { WindowGroup { Stage() } } }
