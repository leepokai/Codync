---
description: Read when changing what a message box shows while it dictates (the bar with X, the wave, stop and send), or what X, stop and send do to the words.
---
# The dictation bar

One bar takes the place of everything in the message box's row but send, from the speech model's download to the
transcript, so nothing jumps between them: an X, the voice as it is recorded over all the width between, stop, and the
box's own send (`DictationBar.swift`, `DictationControls.kt`, `DictationBar.tsx`).

- **The box is the bar alone until there is text**, typed or heard, which then stands above it. The field stays there
  unseen, so a keyboard keeps typing into it. Over an artifact its fold button goes with it: Escape or Back still folds,
  and on the iPhone, which has neither, X or stop brings the button back.
- **X drops the recording** (`discard`): the words it put in the box leave it, a transcript still on its way is ignored, and
  a send waiting for it is off. What the user typed stays, before the recording and since: `DictatedText` (one on each
  client, the same cases in their tests) keeps the words apart from the user's own text, so new words never write over
  what was typed meanwhile either. It finds the words again by where they stand whole in the box, so the user can change
  the text on both sides of them between two sets of words. Typed into the words themselves, it goes after them.
- **Send** is there with an empty box too, for the words still to come; it is never the bot's stop.
- **The wave** (`VoiceWave`, one on each client) is a bar for each tenth of a second, as tall as its loudest moment, and a
  dot where it was quiet or nothing was recorded yet. It moves away from the stop button and fades at both ends. With Reduce
  Motion nothing moves: a still row of dots brightens with the voice.
- **The time isn't shown**; a screen reader hears "Listening" with it.
- The desktop island has the same bar in its field's one row: the words between the X and a shorter wave.
- `dictation_ended` says how each one ended ([events](../../reference/analytics-events.md)).
