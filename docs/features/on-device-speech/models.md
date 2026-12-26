---
description: Read when changing how a language's speech model is downloaded on the iPhone or the Mac, or what dictation and calls show until it is here.
---
# A language's speech model

The system downloads a language's model for the first dictation or call in it (7 to 40 s here), shares it between apps
and updates it; it doesn't count toward the app's size. Until it is here nothing can be heard, so nothing looks like
listening:

- The [dictation bar](../voice-call/dictation-bar.md) reads "Getting ready… 42%" between its X and send.
- A call's bar says "Getting English (United States) speech ready… 42%".
- The X, or hanging up, stops the download. Whatever else ends a dictation meanwhile (sending what is typed, another chat)
  leaves it to finish for the next time.

Failures say what to do: no internet (`offline`), or a download that failed (`download`: the system tries again later by
itself).

## What the system does

`SpeechModels` (`apps/speech-apple`) asks for models through `AssetInventory`.

- Only no longer asking for the language (`AssetInventory.release`) stops a download: cancelling the task or its
  progress doesn't, nor does ending the process, or iOS suspending an app that was left. Two that wait for the same
  language share one download.
- An app may ask for a few languages at once (5 here), so getting one ready lets the others go. Their models stay on
  the device, and are ready again in about 0.04 s.
