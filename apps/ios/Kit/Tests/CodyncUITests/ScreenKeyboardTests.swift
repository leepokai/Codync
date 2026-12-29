import Testing
import UIKit
@testable import CodyncUI

/// A browser's page with its keyboard open, and the address above it.
@MainActor private func pageAndAddress() -> (UIWindow, ScreenCanvas, UITextField) {
    let window = UIWindow(frame: CGRect(x: 0, y: 0, width: 320, height: 640))
    let controller = UIViewController()
    window.rootViewController = controller
    let canvas = ScreenCanvas(picture: UIImageView())
    canvas.frame = CGRect(x: 0, y: 60, width: 320, height: 500)
    let address = UITextField(frame: CGRect(x: 0, y: 0, width: 320, height: 44))
    controller.view.addSubview(canvas)
    controller.view.addSubview(address)
    window.makeKeyAndVisible()
    canvas.setKeyboard(true)
    return (window, canvas, address)
}

@MainActor private func hasKeys(_ canvas: ScreenCanvas) -> Bool { canvas.subviews.contains { $0.isFirstResponder } }

@MainActor @Test func hidingThePagesKeyboardLeavesTheAddressItsKeys() {
    let (window, canvas, address) = pageAndAddress()
    defer { window.isHidden = true }
    #expect(hasKeys(canvas))

    #expect(address.becomeFirstResponder())
    canvas.setKeyboard(false)
    #expect(address.isFirstResponder)

    canvas.setKeyboard(true)
    #expect(hasKeys(canvas))
}

@MainActor @Test func hidingThePagesKeyboardKeepsAHardwareKeyboardOnThePage() {
    let (window, canvas, _) = pageAndAddress()
    defer { window.isHidden = true }
    canvas.setKeyboard(false)
    #expect(hasKeys(canvas))
}
