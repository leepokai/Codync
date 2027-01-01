---
description: Read when changing the phones' + → Camera, such as its controls, the photo it makes, what it says without access or a camera, or when it closes.
---
# The camera card

+ → Camera puts the live camera in a large rounded card where the message box was (the chat stays above it), grown out
of the + (`Motion.layout`). iPhone: `CameraCard` + `CameraCapture` (AVFoundation) in `CodyncUI/Chat/Camera/`, the
state and photo handoff in CodyncKit's `ComposerCamera.swift`; Android: `CameraCard.kt` (CameraX `Preview` +
`ImageCapture`) and `ComposerCamera.kt`. Both are in the bot's box and a thread's box where it takes files.

- Controls along the bottom, over the picture: Back, or Android's own (no photo), the shutter, and "…" (the system menu
  on iPhone, `DropdownMenu` on Android) with Front camera / Back camera where the device has both, and Flash (Auto, On,
  Off) where the lens has one.
- The shutter takes one photo and closes the card with it among the box's files, named `camera-<seconds>.jpg`: upright
  for how the phone was held (the EXIF turn applied), at most 4096 pixels on its long side, JPEG at 0.85 quality, as a
  Photos pick or a converted HEIC. The front camera's preview is a mirror; its photo is not, so text in it reads the
  right way (the system Camera app's default). A shot that fails says so on the card, which stays open. One shot at a
  time: the shutter waits until the last one is in the box, and Back while it is still being converted drops it.
- Permission: choosing Camera asks the first time (iPhone `NSCameraUsageDescription`, Android `CAMERA` at runtime).
  Refused, the card says camera access is off and its **Camera settings** opens the app's settings; allowed there,
  Android starts the camera on return. A device with no camera says so.
- Leaving its page closes it with no photo. On Android that is also a page another tab covers (`OnLeave` in
  `BoxOrCamera`), as when a notification opens a bot's chat over a thread: Back is then the front tab's, and the message
  box is there again when the thread shows. **Known gap** on iPhone, read in the code and not tried: a card another page
  covered is still in the box's place after, its camera off (`CameraCapture.start()` does nothing after `stop()`), until
  its own Back closes it.
- Video isn't recorded.
- Desktop and terminal: none. The desktop's + opens the file panel in one click, and a webcam photo there would add a
  menu step to the common path and a camera entitlement and usage description to the packaged app; a terminal can't
  show a camera.
- Tests: the Simulator and the CI emulator have no camera, so debug builds take `-cameraStandIn photo|denied|unavailable`
  (iPhone launch argument) or the `cameraStandIn` launch extra (Android) in the camera's place
  (`apps/maestro/composer-camera.yaml`). The live preview, the prompt, lens, flash, rotation and mirroring are checked
  on a real phone.
- Analytics: `composer_camera_opened`, and `composer_camera_closed` with `outcome`, `lens` and a failure's `error`
  ([analytics events](../../reference/analytics-events.md)).
