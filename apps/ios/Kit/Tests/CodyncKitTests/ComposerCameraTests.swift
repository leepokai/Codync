import CoreGraphics
import Foundation
import ImageIO
import Testing
import UniformTypeIdentifiers
@testable import CodyncKit

@Test func cameraCardOpensOnWhatTheDeviceAndPermissionAllow() {
    #expect(CameraPhase.opening(access: .allowed, hasCamera: true) == .starting)
    #expect(CameraPhase.opening(access: .notAsked, hasCamera: true) == .starting)
    #expect(CameraPhase.opening(access: .denied, hasCamera: true) == .denied)
    #expect(CameraPhase.opening(access: .restricted, hasCamera: true) == .denied)
    // No camera says so whatever the permission: there is nothing to allow.
    #expect(CameraPhase.opening(access: .denied, hasCamera: false) == .unavailable)
    #expect(CameraPhase.opening(access: .allowed, hasCamera: false) == .unavailable)
}

@Test func onlyALiveCameraTakesAShot() {
    #expect(CameraPhase.live.canShoot)
    for phase in [CameraPhase.starting, .capturing, .denied, .unavailable, .failed(.start)] {
        #expect(!phase.canShoot)
    }
}

@Test func aCameraCardClosedWithoutAPhotoReportsWhatItShowed() {
    #expect(CameraOutcome.closed(at: .live) == .cancelled)
    #expect(CameraOutcome.closed(at: .starting) == .cancelled)
    #expect(CameraOutcome.closed(at: .capturing) == .cancelled)
    #expect(CameraOutcome.closed(at: .denied) == .denied)
    #expect(CameraOutcome.closed(at: .unavailable) == .unavailable)
    #expect(CameraOutcome.closed(at: .failed(.start)) == .failed(.start))
}

@Test func theLensSwitchGoesBothWays() {
    #expect(CameraLens.back.flipped == .front)
    #expect(CameraLens.front.flipped == .back)
}

@Test func aCameraShotBecomesAnUprightJpegAttachment() throws {
    // A 40×20 picture stored sideways (EXIF orientation 6): the attachment is 20×40, the way it was held.
    let shot = try picture(width: 40, height: 20, orientation: 6, type: .heic)
    let file = try OutgoingFile.cameraPhoto(shot, at: Date(timeIntervalSince1970: 1_700_000_000)).get()
    #expect(file.name == "camera-1700000000.jpg")
    #expect(file.data.starts(with: [0xFF, 0xD8]))
    let source = try #require(CGImageSourceCreateWithData(file.data as CFData, nil))
    let image = try #require(CGImageSourceCreateImageAtIndex(source, 0, nil))
    #expect(image.width == 20)
    #expect(image.height == 40)
}

@Test func aCameraShotThatIsNoPictureIsAnEncodeFailure() {
    #expect(throws: CameraFailure.encode) { try OutgoingFile.cameraPhoto(Data("not a picture".utf8)).get() }
}

@Test func cameraEventsCarryTheOutcomeAndLensButNeverThePhoto() throws {
    #expect(AnalyticsEvent.composerCameraOpened.name == "composer_camera_opened")
    #expect(try json(.composerCameraOpened) == "{}")
    let closed = AnalyticsEvent.composerCameraClosed(.attached, lens: .back)
    #expect(closed.name == "composer_camera_closed")
    #expect(try json(closed) == #"{"lens":"back","outcome":"attached"}"#)
    #expect(try json(.composerCameraClosed(.denied, lens: .back)) == #"{"lens":"back","outcome":"denied"}"#)
    #expect(try json(.composerCameraClosed(.failed(.tooLarge), lens: .front))
        == #"{"error":"too_large","lens":"front","outcome":"failed"}"#)
}

private func picture(width: Int, height: Int, orientation: Int, type: UTType) throws -> Data {
    let context = try #require(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                         space: CGColorSpaceCreateDeviceRGB(),
                                         bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
    context.setFillColor(red: 1, green: 0.5, blue: 0, alpha: 1)
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    let image = try #require(context.makeImage())
    let data = NSMutableData()
    let destination = try #require(CGImageDestinationCreateWithData(data, type.identifier as CFString, 1, nil))
    CGImageDestinationAddImage(destination, image, [kCGImagePropertyOrientation: orientation] as CFDictionary)
    #expect(CGImageDestinationFinalize(destination))
    return data as Data
}

private func json(_ event: AnalyticsEvent) throws -> String {
    let encoder = JSONEncoder()
    encoder.outputFormatting = .sortedKeys
    return String(decoding: try encoder.encode(event.properties), as: UTF8.self)
}
