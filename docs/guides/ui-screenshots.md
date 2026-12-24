---
description: Read before you run, read or add to the pictures of the apps' screens, or when one differs and you didn't change it.
---

# UI screenshots

A change to how an app looks hides well in a diff: one number in a shared style moves forty screens. So the main screens of the desktop, Android and iPhone apps are pictured before and after a change, light and dark, and compared pixel by pixel. The pull request lists what differs, and whoever runs it says why ([after code change](after-code-change.md#ui-screenshots)). A difference fails nothing: most are meant.

## Running it

```sh
node tools/ui-screenshots/run.mjs desktop               # this checkout, uncommitted changes included, against its merge base with origin/dev
node tools/ui-screenshots/run.mjs desktop --base HEAD   # against the last commit
node tools/ui-screenshots/run.mjs android               # the same for the Android app
node tools/ui-screenshots/run.mjs ios                   # and the iPhone app, on a Mac
```

It says how many screens differ (`Desktop screens: 88 changed, 48 the same`) and where the report is: one page with both sides of every changed screen. A click opens a picture large, another swaps before and after in place, and *What differs, lit up* shows only the pixels that changed.

- **Allow about half a minute per desktop build and several minutes per phone build** on a Mac. The base's pictures are kept (`~/Library/Caches/codync-ui-screenshots`, `~/.cache` on Linux), separately by app, source files and drawing environment, so the next run draws only the change.
- **Nothing is drawn** when no file changed that a picture can show (`sources` and `except` in each platform module under `tools/ui-screenshots/`).
- **Both sides are drawn here, one after the other.** Fonts and graphics differ from one computer to another, so a picture is only ever compared with one from the same computer. That is also why no picture is committed: the base's come from its own code, checked out in a temporary folder.

## What is pictured

| App | Drawn by | Its screens |
|---|---|---|
| Desktop | The real renderer on made-up data, in Playwright's Chromium: the website demo's build (`apps/desktop/vite.demo.config.ts`, `--mode screenshots`), with more to show in `src/renderer/demo/screens.ts` and `screens-chats.ts` | `apps/desktop/e2e/screenshots/screens.spec.ts`, each in both themes |
| Android | Compose on Robolectric with native graphics, API 36. Each test opens the app on the shared story and draws both themes. | The screen tests under `apps/android/app/src/test/kotlin/com/codync/android/screenshots/`, including widgets |
| iPhone | The Screenshots scheme drives a debug build in a fresh iOS Simulator. It takes its turn among the Maestro runs ([several runs at once](test-stack/maestro.md#several-runs-at-once)) and removes its simulator after each run. | `apps/ios-screenshots/Screenshots.swift`, including sheet and context menus and long pages in both themes |

The desktop suite leaves out what the system draws (menus, window frames, the tray), the terminal and the remote screen, the page inside an artifact's card and viewer (only Electron serves it, so both stay blank), the island, *What's new* (it plays clips) and the pairing sheet (a QR code).

**The pictures are public.** They go on pull requests, so everything in them is made up: names, folders, addresses at `example.com`. Never put a real account, computer name, code or key in the demo's data.

## Adding a screen

A new page, panel, dialog or kind of card gets its picture in the change that adds it:

1. On Android add a named test to the matching subclass of `Screens`. On iPhone add a page or screen in `Screenshots.swift` and identify it by something only the destination shows. Reuse the same screen name across platforms. On desktop add a line to `screens` in `screens.spec.ts`: its name, and the clicks that lead there from the window as it opens. End on something only that screen shows (`await expect(…).toBeVisible()`); never wait a fixed time.
2. When it needs data the demo lacks, add it to `src/renderer/demo/screens.ts` (what the hosts answer) or `screens-chats.ts` (chats). A question the demo has no answer for fails the screen by name.
3. `node tools/ui-story.mjs` in `apps/desktop` writes the same story to `docs/reference/fixtures/ui-story.json`, from which the phones are drawn. `npm test` fails while the file is behind.
4. Run it, and look at the picture in both themes.

A changed step (a renamed button) fails the screen that takes it, here and in CI: bring the line up to date in the same change.

## Keeping the pictures steady

Both phones read the same fictitious host responses. Android keeps Compose motion off and drains the main thread and background work before drawing. A new iPhone simulator may reset accessibility after it finishes booting. The driver waits for the initial reset, enables Reduce Motion and a steady cursor, and reads both settings back. It also leaves what the app asks iOS unanswered for minutes, so no picture's 60 seconds start before the app got its first answer (`StoryApp.init`). On a busy computer iOS still loses a touch or an answer now and then, on another screen each time: a screen that fails is tried once more on a new start of the app, which the run prints as `Tried again: …`, and only one that fails twice fails the run. The app checks Reduce Motion on every camera request and before saving each page so an unexpected reset stops the capture before moving frames reach the cache. The app uses the story clock, hides scroll bars (a long menu shows its own for a while after it opens) and waits for identical frames and any web view to finish drawing. The sample HTML uses the system color scheme so sheet controls have a stable background in both themes.

The same code gives the same pixels, so a difference always comes from the change. There is no tolerance: one that hides noise hides a one-pixel shift too. What makes it so (`apps/desktop/e2e/screenshots/demo.ts` and its `playwright.config.ts`):

- The clock stands still, chance comes from a fixed seed, the hosts answer at once and nothing is asked of the network.
- Motion is reduced, and every CSS animation is taken out except those scrolling drives: text on a layer an animation left behind is drawn slightly differently.
- An icon has a file name of its own for each size it is drawn at. Chromium scales an icon from the closest size it has already decoded, so its pixels would depend on what was on screen before.
- The browser draws a tile whole instead of patching what changed, on one thread, without subpixel text, and in sRGB.
- A screen's steps start once the window, and a page opened from the rail, is full (`visit`, `rail`): a click on a page that still fills can miss, or scroll to where things no longer are.
- A picture is taken once everything due within a second has happened (the page's timers are run ahead), nothing has moved for five frames and two shots in a row are the same.

A screen that differs with no change behind it is a fault of the suite: find what moves and hold it still. To check them all, add a space to a comment in a stylesheet and run with `--base HEAD`: it must say `none changed` (on a clean checkout nothing is drawn).

## The iPhone

A pull request into `dev` that changes what the iPhone's screens are drawn from gets a comment saying so, and the gate names it (`pictures=unexplained:ios`) until whoever runs it, on a Mac, has drawn them and posted what changed:

```sh
node tools/ui-screenshots/run.mjs ios                                     # with everything committed and pushed
node tools/ui-screenshots/post.mjs <n> --from tools/ui-screenshots/out/ios   # lists what changed, together with what CI drew
```

The second line then takes `--meant` as for any other app ([how](after-code-change.md#ui-screenshots)). When no iPhone screen changed there is nothing to say, and it posts that. A report drawn from other files than the pull request's head has is refused, and a push that changes those files asks for the pictures again. The gate holds nothing on it, so a pull request run on Linux or Windows says that nobody drew them.

At night `.github/workflows/ios-e2e-nightly.yml` compares `dev` with where it stood a day before; what changed is in the summary of its job *pictures*.

## In CI

| App | Drawn in CI |
|---|---|
| Desktop, Android | On every push of a pull request into `dev` that touches what their pictures show |
| iPhone | On a release pull request into `main`, and every night what the day changed on `dev`. The account has few macOS runners, so a pull request into `dev` leaves [its pictures](#the-iphone) to whoever runs it |

In `.github/workflows/ui-screenshots.yml` a short job first reads which apps the changed files can show in (`changed.mjs`). One job for each of those draws both sides on one runner, the base being the merge commit's first parent, and uploads the report's page (open for 30 days; GitHub asks you to sign in). A last job keeps one comment on the pull request up to date: which screens changed and how much of each, with links to the pages. While nothing has changed there is no comment.

- **It fails** only when a screen of the change can't be drawn; the iPhone's failing holds no release (`ADVISORY` in `tools/pr-gate.py`), as its pictures only inform there. A base that can't be drawn whole holds nothing, or the change that repairs it could never merge: the screens it lacks count as new, and the report says so.
- **The branch's code runs with a token that only reads and with no secret**, so a fork's pull request runs it too. The job that writes the comment runs only its own script (no package), and reads the report and the address of its page as data. A fork's pull request gets no comment: its report is on the run's page.
- **The pictures themselves are posted by whoever runs the pull request** (`tools/ui-screenshots/post.mjs`). GitHub takes a picture for a comment from a person's login, not from a workflow's token ([cli/cli#14309](https://github.com/cli/cli/issues/14309)).
