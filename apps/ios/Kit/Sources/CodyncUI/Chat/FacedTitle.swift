import CodyncKit
import SwiftUI

/// The bot's face before its thread's title, in the thread's bar. The title says which thread this is: where a narrow
/// phone's buttons leave it less than eight ems beside the face, the face gives it its place (Android `FacedTitle`).
struct FacedTitle<Face: View, Words: View>: View {
    @ViewBuilder let face: Face
    @ViewBuilder let words: Words

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: Space.s8) {
                face
                words
            }
            HStack(spacing: Space.s8) {
                face
                words.frame(minWidth: 0, idealWidth: 8 * 17, maxWidth: .infinity, alignment: .leading)
            }
            words
        }
    }
}
