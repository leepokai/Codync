import CoreGraphics
import Foundation

/// What `browserFrame` answers: the tab in front of one conversation, with a picture when it isn't the one asked from.
public struct BrowserFrame: Decodable, Sendable {
    public struct Picture: Decodable, Sendable {
        /// JPEG.
        public var jpeg: Data
        /// The page's own size, which `BrowserInput`'s places are parts of.
        public var width: Double
        public var height: Double

        public var size: CGSize { CGSize(width: width, height: height) }
    }

    /// A question the page put over itself (`confirm`, `prompt`…), which its picture doesn't show.
    public struct Question: Decodable, Sendable, Equatable {
        /// alert · confirm · prompt · beforeunload
        public var kind: String
        public var text: String
    }

    public var open: Bool
    public var instance: String?
    public var number: UInt64?
    public var control: BrowserState.Control?
    public var url: String?
    public var dialog: Question?
    public var picture: Picture?
}
