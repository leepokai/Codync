---
description: Read when one tap or look at the screen takes minutes on CI's phones, or a flow opens something that moves.
---
# Speed of CI's phones

## Android

A runner has no GPU, so its CPU draws every pixel, and that is what the flows waited for: a full-size frame (1080 × 2400) took 1.0 to 1.4 s, nearly all of it in the render thread, and with a bot's timer and the caret redrawing a chat each second the emulator never caught up, so one tap or typed line lasted minutes on the slowest of the four or five CPU models a runner may have. The Maestro shards therefore run the same Pixel 7 at half the pixels each way (`tools/ci-android-display.sh`: 540 × 1200 at 210 dpi, the size in dp unchanged, the status bar, cutout, navigation bar and gesture strips measured the same in dp). Measured one after the other on the same runner, three runners (2026-12-15): five flows took 6 to 7 minutes instead of 10 to 19, the slowest tap 8 to 9 s instead of 18 to 198, and the frames over 0.7 s fell from 600 to 1850 to under 100. The instrumented suite, which checks pixels, keeps the full size. What made no difference, or worse: `-gpu lavapipe`, 3 cores instead of 4 (same times); `-gpu swiftshader` (the emulator dies); the ATD system image (four times as fast, because it draws nothing: every screenshot is black); `wm size` (the app draws less, the screen is still composed at full size, and the navigation bar could keep its old height).

## iPhone

The macOS runners have no GPU for the simulator either, so anything that keeps moving takes the CPU the flows wait for. Two things did (release 2.64.0, 2026-12-16; CPU of the simulator's processes on a developer's Mac, as a share of one core):

- **The welcome screen**, whose bots never stop: 90%, and 111% with iOS's sign-in question over it, against 2% with Reduce Motion. On CI one look at that screen took up to three minutes, so `sign-in-cancel`'s 60 s wait ended before a look found the question, and its retry lost Maestro's driver. `maestro-run.mjs` turns the simulator's Reduce Motion on for the flows that clear the app (they all open on that screen) and puts it back after them; the other flows keep their motion.
- **The website's home page in Safari**, which `markdown-link` opened: 83%, against 3% for a page of text. One look at the screen went from 0.5 to 12 s as Safari came up, and the machine then all but stopped for an hour, calls to its own host included (why for that long isn't known). The flow now opens `codync.dev/robots.txt` and stops the browser even when it fails, so it isn't left drawing for the flows after it. A flow that opens a web page opens a still one.
