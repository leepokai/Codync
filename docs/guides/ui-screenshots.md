---
description: Read before you run, read or add to the pictures of the apps' screens, or when one differs and you didn't change it.
---

# UI screenshots

A change to how an app looks hides well in a diff: one number in a shared style moves forty screens. CI compares the desktop and Android apps' main screens before and after a change, light and dark, pixel by pixel. The [iPhone comparison](#the-iphone) is optional and local. For the two apps CI checks, the pull request lists what differs and whoever runs it says why ([after code change](after-code-change.md#ui-screenshots)). A difference fails nothing: most are meant. The texts on them are measured too, and one that doesn't fit its box does fail ([text that fits](#text-that-fits)).

## Contents

- [Running it](#running-it)
- [What is pictured](#what-is-pictured)
- [Adding a screen](#adding-a-screen)
- [Text that fits](#text-that-fits)
- [Keeping the pictures steady](#keeping-the-pictures-steady)
- [The iPhone](#the-iphone)
- [In CI](#in-ci)

## Running it

```sh
node tools/ui-screenshots/run.mjs desktop               # this checkout, uncommitted changes included, against its merge base with origin/dev
node tools/ui-screenshots/run.mjs desktop --base HEAD   # against the last commit
node tools/ui-screenshots/run.mjs ios                   # the same for the iPhone app, on a Mac
node tools/ui-screenshots/run.mjs android               # and the Android app: CI's (below)
```

It says how many screens differ (`Desktop screens: 88 changed, 48 the same`) and where the report is: one page with both sides of every changed screen. A click opens a picture large, another swaps before and after in place, and *What differs, lit up* shows only the pixels that changed.

- **Allow about half a minute per desktop build and several minutes per phone build** on a Mac. The base's pictures are kept (`~/Library/Caches/codync-ui-screenshots`, `~/.cache` on Linux), separately by app, source files and drawing environment, so the next run draws only the change.
- **Android is CI's**: here the command refuses, since [Android runs in the cloud](test-stack/in-the-cloud.md). Its pictures and measured texts come from [CI](#in-ci), on the pull request.
- **Android needs an OpenJDK build** (`JAVA_HOME`; CI has Temurin 21): on Oracle's JDK 21 most screens fail with "No bots yet".
- **Nothing is drawn** when no file changed that a picture can show (`sources` and `except` in each platform module under `tools/ui-screenshots/`).
- **Both sides are drawn here, one after the other.** Fonts and graphics differ from one computer to another, so a picture is only ever compared with one from the same computer. That is also why no picture is committed: the base's come from its own code, checked out in a temporary folder.

## What is pictured

| App | Drawn by | Its screens |
|---|---|---|
| Desktop | The real renderer on made-up data, in Playwright's Chromium: the website demo's build (`apps/desktop/vite.demo.config.ts`, `--mode screenshots`), with more to show in `src/renderer/demo/screens.ts` and `screens-chats.ts` | `apps/desktop/e2e/screenshots/screens.ts`, each in both themes |
| Android | Compose on Robolectric with native graphics, API 37 (Android 17). Each test opens the app on the shared story and draws both themes. | The screen tests under `apps/android/app/src/test/kotlin/com/codync/android/screenshots/`, including widgets |
| iPhone | The Screenshots scheme drives a debug build in a fresh iOS Simulator. It takes its turn among the Maestro runs ([several runs at once](test-stack/maestro.md#several-runs-at-once)) and removes its simulator after each run. | `apps/ios-screenshots/Screenshots.swift`, including sheet and context menus and long pages in both themes |

The desktop suite leaves out what the system draws (menus, window frames, the tray), the terminal and the remote screen, the page inside an artifact's card and viewer (only Electron serves it, so both stay blank), *What's new* (it plays clips), and the [island](../features/notch-island.md) while it is closed, with no bot at work or saying that a bot is done (gone after 5 s).

**The pictures are public.** They go on pull requests, so everything in them is made up: names, folders, addresses at `example.com`. Never put a real account, computer name, code or key in the demo's data.

## Adding a screen

A new page, panel, dialog or kind of card gets its picture in the change that adds it:

1. On Android add a named test to the matching subclass of `Screens`. For optional iPhone coverage, add a page or screen in `Screenshots.swift` and identify it by something only the destination shows. Reuse the same screen name across platforms. On desktop add a line to `screens` in `screens.ts`: its name, and the clicks that lead there from the window as it opens. End on something only that screen shows (`await expect(…).toBeVisible()`); never wait a fixed time.
2. When it needs data the demo lacks, add it to `src/renderer/demo/screens.ts` (what the hosts answer) or `screens-chats.ts` (chats). A question the demo has no answer for fails the screen by name.
3. `node tools/ui-story.mjs` in `apps/desktop` writes the same story to `docs/reference/fixtures/ui-story.json`, from which the phones are drawn. `npm test` fails while the file is behind.
4. Check both themes on desktop and Android. A targeted screenshot suffices for iPhone UI evidence.

A changed step (a renamed button) fails the screen that takes it, wherever the comparison runs: bring the line up to date in the same change.

## Text that fits

Every screen above, and every page and sheet of the terminal, is also drawn where texts have the least room, and each text on it is measured. A new screen is measured as soon as it is pictured. It fails, naming the screen, the look and the words, where a text:

- sticks out of its button, card or the screen, or lies over a neighbour,
- is cut anywhere but in an "…", or is a text of the app's own (one in the [catalogs](localization.md), with any number in it) that ends in one,
- runs down a column a few letters wide,

and also where its neighbours press an icon flat (on Android a switch or a whole text too), on the desktop where an icon or a button sticks out of its box, a list scrolls through a slit a line or two high, or a text lies where no scrolling reaches it: out of the window, or above the start of its list, and in the terminal where the row that is picked, or the field typed in, is out of sight. A text past the end of a row that scrolls sideways is no finding: it is a scroll away, on the iPhone also where the row doesn't clip it (`.scrollClipDisabled()`).

```sh
node tools/ui-screenshots/text-fit.mjs desktop   # or ios, on a Mac (android's are CI's); leaves a picture of each finding
cd host && cargo nextest run -E 'test(/^tui::story/)'   # the terminal, with its host tests
```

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

A screen that differs with no change behind it is a fault of the suite: find what moves and hold it still. The pull request that does so can still list that screen, because the base is drawn by its own suite: say so there.

To check them all, add a space to a comment in a stylesheet and run with `--base HEAD`: it must say `none changed` (on a clean checkout nothing is drawn). One run can say so by luck, as a screen with two versions matches the base's picture at least half of the time. Run it ten times: only the first run draws both sides, as the base's pictures are kept.

## The iPhone

The full iPhone comparison and text measurement run only on request on a Mac. Neither release nor nightly testing needs them. A UI change still needs [screenshots of the change](after-code-change.md#screenshots).

```sh
node tools/ui-screenshots/run.mjs ios
node tools/ui-screenshots/text-fit.mjs ios
```

To share an optional comparison on a pull request, commit and push before drawing it. Add `--from tools/ui-screenshots/out/ios` to the [two posting commands](after-code-change.md#ui-screenshots). The report must match the pull request's head and base.

## In CI

Desktop and Android run on pull requests into `dev` that touch what their pictures show, including the shared language and announcement files under `apps/ios/`.

In `.github/workflows/ui-screenshots.yml` a short job first reads which apps the changed files can show in (`changed.mjs`). One job for each of those draws both sides on one runner, the base being the merge commit's first parent, and uploads the report's page (open for 30 days; GitHub asks you to sign in). A last job keeps one comment on the pull request up to date: which screens changed and how much of each, with links to the pages. While nothing has changed there is no comment.

- **The pictures fail** only when a screen of the change can't be drawn. A base that can't be drawn whole holds nothing, or the change that repairs it could never merge: the screens it lacks count as new, and the report says so.
- **The texts fail** when one doesn't fit (`desktop-text`, `android-text`), and the job keeps pictures of the findings for 14 days. The terminal's are among the [host tests](test-stack/host-tests.md).
- **The branch's code runs with a token that only reads and with no secret**, so a fork's pull request runs it too. The job that writes the comment runs only its own script (no package), and reads the report and the address of its page as data. A fork's pull request gets no comment: its report is on the run's page.
- **The pictures themselves are posted by whoever runs the pull request** (`tools/ui-screenshots/post.mjs`). GitHub takes a picture for a comment from a person's login, not from a workflow's token ([cli/cli#14309](https://github.com/cli/cli/issues/14309)).
