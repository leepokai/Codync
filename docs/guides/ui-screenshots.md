---
description: Read before you compare an app's screens before and after a change, measure whether the texts on them fit, or add a screen to either.
---

# UI screenshots

A change to how an app looks hides well in a diff: one number in a shared style moves forty screens. One script draws an app's main screens before and after a change, light and dark, and compares them pixel by pixel. Another measures the texts on the same screens and names each that [doesn't fit its box](#text-that-fits).

**Both run only when someone asks for them** ([why](#why-by-hand)): no pull request, release or nightly run starts either, and no merge needs one. A pull request that changes what an app shows still has [pictures of the screens it alters, before and after](after-code-change.md#screenshots), which whoever makes it takes: Android's by asking for this comparison, [in the cloud](#android-in-the-cloud).

## Contents

- [Running it](#running-it)
- [Android, in the cloud](#android-in-the-cloud)
- [What is pictured](#what-is-pictured)
- [Adding a screen](#adding-a-screen)
- [Text that fits](#text-that-fits)
- [Keeping the pictures steady](#keeping-the-pictures-steady)
- [Why by hand](#why-by-hand)

## Running it

Worth it for a change that may move screens it isn't about: a shared style, a component many pages use, a font, a library that draws.

| App | Its screens before and after | The texts that don't fit | Runs on |
|---|---|---|---|
| Desktop | `node tools/ui-screenshots/run.mjs desktop` | `node tools/ui-screenshots/text-fit.mjs desktop` | any computer |
| iPhone | `node tools/ui-screenshots/run.mjs ios` | `node tools/ui-screenshots/text-fit.mjs ios` | a Mac |
| Android | `node tools/cloud-tests.mjs --pictures` | `node tools/cloud-tests.mjs --text-fit` | [the cloud](#android-in-the-cloud), from any computer |

The comparison is of this checkout, uncommitted changes included, with its merge base with `origin/dev`; `--base HEAD` compares it with the last commit. It says how many screens differ, each counted once for light and once for dark (`Desktop screens: 88 changed, 48 the same`), and where the report is: one page with both sides of every changed screen. A click opens a picture large, another swaps before and after in place, and *What differs, lit up* shows only the pixels that changed.

- **Allow about half a minute per desktop build, two for its texts, and several minutes per iPhone build.** The base's pictures are kept (`~/Library/Caches/codync-ui-screenshots`, `~/.cache` on Linux), separately by app, source files and drawing environment, so the next run draws only the change.
- **Nothing is drawn** when no file changed that a picture can show (`sources` and `except` in each platform module under `tools/ui-screenshots/`).
- **Both sides are drawn on one computer, one after the other.** Fonts and graphics differ from one computer to another, so a picture is only ever compared with one from the same computer. That is also why no picture is committed: the base's come from its own code, checked out in a temporary folder.
- **A base that can't be drawn whole ends no run**: the screens it lacks count as new, and the report says so.
- **To show a difference on a pull request**, attach the pictures that matter from the report's folder, `before/` and `after/` in `tools/ui-screenshots/out/<app>/` (Android's [come back elsewhere](#android-in-the-cloud)): [how](after-code-change.md#screenshots).

## Android, in the cloud

[No computer of ours builds the Android app](test-stack/in-the-cloud.md), so there `run.mjs android` refuses and names the command. Commit, push the branch (no pull request needed), then ask for one of the two or both, beside other tests or alone:

```sh
python3 tools/run-long.py -- 'node tools/cloud-tests.mjs --pictures --text-fit'
```

One machine does both, one after the other: 16 to 25 minutes for the pictures and 20 to 30 for the texts, with the app's build. The base is the commit the branch left `origin/dev` at. What it found comes back in `build/cloud-tests/<run>/android-screens/`: `android/android.html` with `before/` and `after/` beside it, which hold only the screens that differ, and `android-text/` with a picture of each text that doesn't fit. When no file changed that a picture can show, there is no `android/` and the command doesn't say why: the job's log does.

- **It draws every main screen**: no option picks some. One that no test draws yet is missing from `before/`, even when the change [adds its test](#adding-a-screen), because the base is drawn by its own tests. Both sides of it take [two runs](test-stack/in-the-cloud.md#what-comes-back): with the test alone, then with the change.
- **It ends with 1 when a text doesn't fit**, `dev`'s own included, or a screen of the change can't be drawn. On a pull request's head that holds no merge: `tools/pr-gate.py` passes over how the job ended (`ADVISORY`). It does wait for it to end, up to 75 minutes from its start.
- **The app's tests that draw need an OpenJDK build** (`JAVA_HOME`; the job has Temurin 21): on Oracle's JDK 21 most screens fail with "No bots yet".

## What is pictured

| App | Drawn by | Its screens |
|---|---|---|
| Desktop | The real renderer on made-up data, in Playwright's Chromium: the website demo's build (`apps/desktop/vite.demo.config.ts`, `--mode screenshots`), with more to show in `src/renderer/demo/screens.ts` and `screens-chats.ts` | `apps/desktop/e2e/screenshots/screens.ts`, each in both themes |
| Android | Compose on Robolectric with native graphics, API 37 (Android 17). Each test opens the app on the shared story and draws both themes. | The screen tests under `apps/android/app/src/test/kotlin/com/codync/android/screenshots/`, including widgets |
| iPhone | The Screenshots scheme drives a debug build in a fresh iOS Simulator. It takes its turn among the Maestro runs ([several runs at once](test-stack/maestro.md#several-runs-at-once)) and removes its simulator after each run. | `apps/ios-screenshots/Screenshots.swift`, including sheet and context menus and long pages in both themes |

The desktop suite leaves out what the system draws (menus, window frames, the tray), the terminal and the remote screen, the page inside an artifact's card and viewer (only Electron serves it, so both stay blank), *What's new* (it plays clips), and the [island](../features/notch-island.md) while it is closed, with no bot at work or saying that a bot is done (gone after 5 s).

**The pictures may become public**, on a pull request, so everything in them is made up: names, folders, addresses at `example.com`. Never put a real account, computer name, code or key in the demo's data.

## Adding a screen

A new page, panel, dialog or kind of card gets its picture in the change that adds it:

1. On Android add a named test to the matching subclass of `Screens`. For optional iPhone coverage, add a page or screen in `Screenshots.swift` and identify it by something only the destination shows. Reuse the same screen name across platforms. On desktop add a line to `screens` in `screens.ts`: its name, and the clicks that lead there from the window as it opens. End on something only that screen shows (`await expect(…).toBeVisible()`); never wait a fixed time.
2. When it needs data the demo lacks, add it to `src/renderer/demo/screens.ts` (what the hosts answer) or `screens-chats.ts` (chats). A question the demo has no answer for fails the screen by name.
3. `node tools/ui-story.mjs` in `apps/desktop` writes the same story to `docs/reference/fixtures/ui-story.json`, from which the phones are drawn. `npm test` fails while the file is behind.
4. Check both themes on desktop and Android. A targeted screenshot suffices for iPhone UI evidence.

A changed step (a renamed button) fails the screen that takes it, and only once someone runs the comparison: search `screens.ts`, the Android tests and `Screenshots.swift` for the button you rename, and bring the line up to date in the same change.

## Text that fits

Every screen above, and every page and sheet of the terminal, is also drawn where texts have the least room, and each text on it is measured. A new screen is measured as soon as it is pictured. It fails, naming the screen, the look and the words, where a text:

- sticks out of its button, card or the screen, or lies over a neighbour,
- is cut anywhere but in an "…", or is a text of the app's own (one in the [catalogs](localization.md), with any number in it) that ends in one; Android's ruler passes over **Planning · read only**, [which may](../design/visual-language/text-that-fits.md),
- runs down a column a few letters wide,

and also where its neighbours press an icon flat (on Android a switch or a whole text too), on the desktop where an icon or a button sticks out of its box, a list scrolls through a slit a line or two high, or a text lies where no scrolling reaches it: out of the window, or above the start of its list, and in the terminal where the row that is picked, or the field typed in, is out of sight. A text past the end of a row that scrolls sideways is no finding: it is a scroll away, on the iPhone also where the row doesn't clip it (`.scrollClipDisabled()`). Nor is what shows of the page beside the phones' open drawer: an edge of it, under a veil.

The apps' texts are measured [by hand](#running-it), and each finding leaves a picture. The terminal's are among the host's tests, which run with every change of it: `cargo nextest run -E 'test(/^tui::story/)'` in `host/`.

| App | Where |
|---|---|
| Desktop | Windows 688, 985, 1180 and 1440 wide, at their lowest and as tall as what they scroll, the default and the largest text, English, German and Russian; the pairing window and the island at their own size (`e2e/screenshots/text-fit.spec.ts`; `npm run text-fit` with its options). `ruler.spec.ts` holds a page for each mistake the ruler must name |
| Android | Phones 412, 360 and 320 wide, text up to twice as large, English, German and Russian (`TextFit.kt`) |
| iPhone | Phones 402, 375 and 320 wide, text up to the largest accessibility size, in English (`TextRuler.swift`). `TextRulerTests.swift`, a [Kit test](development.md#component-checks), holds what it must and must not call cut |
| Terminal | Windows from 40 × 12 to 130 × 44, English, German, Russian and Japanese; of a long list the first eight rows picked in each, every other row in one of them (`host/src/tui/story.rs`, `view/fit.rs`) |

Each app is measured on the story's own names and on longer ones: what `docs/reference/fixtures/long-words.json` adds to each name, title and path.

**What to do about a finding**: use the shared piece for that kind of text ([text that fits](../design/visual-language/text-that-fits.md)); a neighbour squeezed out of its box is often a text beside it that doesn't give way. An icon that outgrows its tile as the text grows gets one size for every text size (desktop: [text size](desktop-styles.md#tokens-stylesthemecss)). The iPhone's ruler knows a text by what VoiceOver says where it stands: one that says more than it shows ("38%", read as "38% used") counts as cut, so read its row as one (`.accessibilityElement(children: .combine)`). A window or a name never gets easier to pass the check.

**What it can't see**: words that only the user's data makes long in a way the story lacks; what the desktop suite leaves out (above); the iPhone in other languages (its larger text stands in for longer words), what is typed in its fields, and a text of the app's own cut in a row VoiceOver reads as one; on the phones, widgets and web pages, and a text that lies over something it doesn't scroll with. Look at those yourself.

## Keeping the pictures steady

Both phones read the same fictitious host responses. Android keeps Compose motion off and drains the main thread and background work before drawing. A new iPhone simulator may reset accessibility after it finishes booting. The driver waits for the initial reset, enables Reduce Motion and a steady cursor, and reads both settings back. It also leaves what the app asks iOS unanswered for minutes, so no picture's 60 seconds start before the app got its first answer (`StoryApp.init`). On a busy computer iOS still loses a touch or an answer now and then, on another screen each time: a screen that fails is tried once more on a new start of the app, which the run prints as `Tried again: …`, and only one that fails twice fails the run. The app checks Reduce Motion on every camera request and before saving each page so an unexpected reset stops the capture before moving frames reach the cache. The app uses the story clock, hides scroll bars (a long menu shows its own for a while after it opens) and waits for identical frames and any web view to finish drawing. The sample HTML uses the system color scheme so sheet controls have a stable background in both themes.

The same code gives the same pixels, so a difference always comes from the change. There is no tolerance: one that hides noise hides a one-pixel shift too. What makes it so (`apps/desktop/e2e/screenshots/demo.ts` and its `playwright.config.ts`):

- The clock stands still, chance comes from a fixed seed, the hosts answer at once and nothing is asked of the network.
- Motion is reduced, and every CSS animation is taken out except those scrolling drives: text on a layer an animation left behind is drawn slightly differently.
- An icon has a file name of its own for each size it is drawn at. Chromium scales an icon from the closest size it has already decoded, so its pixels would depend on what was on screen before.
- The browser draws a tile whole instead of patching what changed, on one thread, without subpixel text, and in sRGB.
- A screen's steps start once the window, and a page opened from the rail, is full (`visit`, `rail`): a click on a page that still fills can miss, or scroll to where things no longer are.
- A picture is taken once the page stands still: everything due within a second has happened (the page's timers are run ahead) and nothing has moved for five frames. Then two shots in a row must be the same.
- Before that the pointer goes to the window's corner, and only once the page stands still as well. A click on a menu's row can open other rows under the pointer. Chromium says so a frame later, and the menu puts its lit row (`data-highlighted`) out only when the pointer leaves one: moved at once, it left that row lit in some runs and not in others. The two waits run the page's timers two seconds ahead, so what a step shows for less than that is in no picture.

A screen that differs with no change behind it is a fault of the suite: find what moves and hold it still. A comparison of that fix can still show the screen, because the base is drawn by its own suite.

To check them all, add a space to a comment in a stylesheet and run with `--base HEAD`: it must say `none changed` (on a clean checkout nothing is drawn). One run can say so by luck, as a screen with two versions matches the base's picture at least half of the time. Run it ten times: only the first run draws both sides, as the base's pictures are kept.

## Why by hand

**Decision (2026-12-31, the maintainer): nothing draws, compares or measures the apps' screens by itself.** It replaces the check of the desktop's and Android's screens on every pull request into `dev` that touched them, and that of the iPhone's on releases and at night. `UI screenshots` was that workflow: it listed the screens a push changed, and the agent running the pull request gave a reason for each.

Measured from 2026-12-28 to 31, in 3.6 days (202 pushes that drew an app, all of them on Linux machines):

| | A push that drew Android too (161) | The desktop alone (41) | All |
|---|---|---|---|
| Machine time a push, on average | 42 min | 8 min | 35 min, 122 hours in all |
| Pushes whose last check it was | 108 | 5 | 113 |
| How much sooner the push's checks are in without it, median | 6 min | 0 | 2 min; 17 or more for a tenth of the pushes |

In that time it failed one push, for a text that didn't fit; a difference never failed one, by design.

**What it costs**: a screen that moved, a text that runs out of its box, or a step the suites can no longer take shows only when someone looks. What still runs by itself is in [text that fits](../design/visual-language/text-that-fits.md#what-is-checked): the lints for how a text is written, the terminal's texts, and three places in the desktop's e2e specs.
