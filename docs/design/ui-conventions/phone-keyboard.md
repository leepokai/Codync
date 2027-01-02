---
description: Read when adding a phone screen, sheet or dialog with a text field, when the phones' keyboard stays up or goes when it shouldn't, when a sheet or an iPad's tab starts over as the keyboard goes, or when a view sees to its keyboard itself.
---

# The phones' keyboard

On both phones two gestures put the keyboard away wherever something is typed: on a page, in a sheet, in a dialog, in a sign-in's terminal. A page does nothing for it, and a new one has it from the start.

- **A drag down**, anywhere. What scrolls there scrolls with the same drag, but a sheet stays where it is and a dialog stays open: while something is typed the first drag is about the keyboard, and the next one closes the sheet.
- **A tap on empty ground.** A button, a row, a link or another field takes its first tap as ever, and the keyboard stays up for it. A tap beside a dialog still closes it.

A tab that comes in front of the one typed in puts it away as well, however it got there: a link, an alert, or on an iPad its row of tabs, which a keyboard leaves in reach. iOS sees to that by itself, `TabLayer` on Android.

**On iPhone and iPad nothing that changes with the keyboard goes into the environment** (`keyboard_in_environment` in `apps/ios/.swiftlint.yml`). It goes on to the tabs and to every sheet over a page, and SwiftUI gives them their state again in the middle of what made the keyboard go: an iPad's new tab stayed blank under a keyboard nobody typed on, and a key saved four sheets deep closed two of them (iOS 27.2). A page reads its room in a `GeometryReader` (`PageEnd.swift`), and the one view that waits for the keyboard reads `AppStore.keyboardIsUp`.

What was typed stays, a word still being composed (Zhuyin, Pinyin) too. With a hardware keyboard, and so none on the screen, both gestures do what they do while nothing is typed.

| | Code | How |
| --- | --- | --- |
| iPhone | `putsKeyboardAway` (`CodyncKit`'s `Design/KeyboardAway.swift`) at the root of the app and of the share sheet | Two gesture recognizers on the window, which has every sheet and dialog in it. Only what moves a sheet waits for the drag: the pan of the view round the sheet, and of its page while that is at its top. SwiftUI's buttons have gestures that come before the tap. A `UIControl`, such as a system bar's button, has none, so the tap leaves alone one that can be pressed: enabled, with an action or a menu. The title such a bar draws is a control too, but can be pressed only where it has a menu, as the model panel's |
| Android | `putsKeyboardAway` (`design/KeyboardAway.kt`) at the `OverlayRoot` | Hears each finger before the page does and takes nothing from it. A tap that something on the page takes, such as a button, is not the keyboard's. `SheetFrame` and `ModalDim` ask the same `KeyboardKeeper` whether a drag is the keyboard's |

A window of its own would not be heard, so lint refuses one: `own_window` in `apps/ios/.swiftlint.yml`, `androidx.compose.ui.window.*` in `apps/android/config/detekt.yml`.

Left out, because they see to their keyboard themselves:

- **A chat's and a thread's message box**: dragging the messages leaves the keyboard up on Android, and takes it along under the finger on iPhone. A sheet over the box puts the keyboard away as it opens. On Android it stays away. On iPhone it comes back as the sheet closes, or earlier: opening the model panel's agent menu brings it up with the panel still open (iOS 27.2). It is the box's there too, so the first drag closes the sheet and the keyboard stays, until something in the sheet itself is typed in. A new thread's box and the one over an artifact are not left out; only a tap on the artifact is [the artifact's own](../../features/artifacts/viewer.md#message-button-and-box).
- **Typing on the remote screen or in the bot's browser**: a drag there is the computer's.
- **A text longer than its box** (a routine's instructions past eight lines): a drag on it scrolls the text. Beside it, the drag puts the keyboard away.

Such a view says so: on the iPhone `.keepsKeyboard(true)` on its `TextField(axis: .vertical)`, or the UIKit field itself in `KeyboardAway.leftOut`; on Android `Modifier.keepsKeyboard()`, or `KeepsKeyboard` while an Android view has the focus (`CanvasInput`). A text longer than its box says so by itself, but for an Android field of its own: `Modifier.keepsKeyboardWhileScrolled`.

`keyboard_stayed` counts a keyboard that is still up a second after one of the two ([events](../../reference/analytics-events.md)).

On Android both gestures begin to work with the keyboard's first frame. The window knows of the keyboard a moment before the page does (`WindowInsets.isImeVisible`, which `putsKeyboardAway` asks as the finger lands), and a finger that lands in between leaves it up and isn't counted. An instrumented test can be that early (`ConversationKeyboardTest`, three runs on 2027-01-01): one that drags or taps with the keyboard up waits for `HearsKeyboard`, not for `showsKeyboard` (both in `NavigationControls.kt`).
