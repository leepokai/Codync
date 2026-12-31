# Apps

Rules for the iPhone, Android and desktop apps and every other UI (the terminal UI in `host/src/tui/`, the site's pictures of the apps in `web/`), on top of the root [AGENTS.md](../AGENTS.md). They stand together because a UI change lands in every client at once.

## Structure

- `ios/`: iPhone app (SwiftUI); widgets in `ios/Widgets/`. Its Swift package `ios/Kit/` (iOS only): `CodyncKit` (models, client, theme, avatars, design primitives; also used by the widgets and the notification extension) + `CodyncUI` (`BotStore` + screens); tests in `ios/Kit/Tests/CodyncKitTests/`.
- `android/`: Android app (Kotlin, Jetpack Compose), ported from the iPhone app and following it (gaps in [android-app.md](../docs/plans/android-app.md)): `core` (models, crypto, transport), `design` (Codync's components), `app` (screens, store, widgets): [android/README.md](android/README.md).
- `desktop/`: desktop app for macOS, Linux and Windows (Electron, React, TypeScript: menu bar/tray + chat window): [desktop app](../docs/architecture/desktop-app.md), styled per [desktop styles](../docs/guides/desktop-styles.md). `screen-macos` and `screen-linux`: remote screen helpers.
- `speech-apple/`: Apple's speech recognition, a Swift package the iPhone app and the Mac's speech helper share: [on-device speech](../docs/features/on-device-speech.md).
- Clients render host state and send intents through the host API; they keep only UI state and device-only work (mic/speech, Keychain, push decryption; desktop main process: host service, SSH, updates).

## Cross-platform UI changes

- Any UI change in any client must include the corresponding updates to the other clients in the same change: iOS (`apps/ios/`, `apps/ios/Kit/Sources/CodyncUI/`), Android (`apps/android/app/`), desktop (`apps/desktop/src/renderer/`, macOS, Linux and Windows), and terminal UI (`host/src/tui/`). This applies in every direction. The iPhone and Android apps go further: every change to either one, not only UI (behavior, flows, copy, tests, docs), lands in the other in the same change and is checked on both before it reaches `main`, contributor PRs included (the iPhone on a Mac's simulator; everything Android, Gradle included, [in the cloud](../docs/guides/test-stack/in-the-cloud.md) with `node tools/cloud-tests.mjs`, on every computer: [who tests what](../docs/guides/test-stack/who-tests-what.md)); only Apple-only or Android-only capabilities stay on one side.
- Keep shared features, actions, terminology, displayed information, and loading, empty, error, and permission states consistent. Adapt layout, controls, and input to each platform, including terminal keyboard interaction, while preserving the same user-facing behavior.
- Inspect every client's corresponding implementation before finishing a UI task. Implement applicable changes together; do not silently defer another client. For a platform-only change or an unsupported capability, document which clients are unaffected and the concrete reason in the change summary.
- Validate each affected client with its relevant build/tests and UI checks. Report any checks that could not run and why.
- The desktop app is one codebase for macOS, Linux and Windows: platform differences go through `window.codync.platform` checks or the main process, never a fork of a view.
- The website shows the apps too: update every place in `web/` that pictures the changed UI, in the same change ([web/AGENTS.md](../web/AGENTS.md)).
- When a phone app changes, its users' notes go under *What's New* in the pull request's description, never in a `WhatsNew.md`: only the release branch writes those ([versioning](../docs/guides/versioning.md#how)).

## UI on every client

- Buttons an icon can express are icon-only (with tooltip / accessibility label); text only where an icon would be ambiguous (approval choices). How things look (ink, fill steps, type roles, spacing, radius, the card's anatomy) follows [visual language](../docs/design/visual-language.md): a padding, margin, gap, corner, type size or color is a token, never a number of your own, and the lint names the one to use (desktop `npm run lint:css -- --fix`, phones `node tools/phone-design-values.mjs --fix` write it).
- Every tap that shows/hides something animates (`Motion`). Anything with a background fill gets no border line.
- Controls default to the shared custom components. The system menus, pickers, toggles, lists, dialogs, sheets, bars and loading indicators are out, except where the iPhone section names them: SwiftLint, ESLint and detekt reject them and name the component to use ([lint rules](../docs/guides/clean-code.md#lint-rules); a rule's `excluded` lists its exceptions).

## iPhone

- **Swift 6** strict concurrency with the latest syntax: SwiftUI lifecycle and modern APIs (`@Observable`, `@State`, `@Environment`), structured concurrency (`async/await`, `TaskGroup`) over Combine, `sending` / `nonisolated` / `@MainActor` per Swift 6 rules; no unchecked sendability. Four-space indentation; files named after their main `UpperCamelCase` type, role suffixes such as `View`, `Row`, `Store`. Tests: Swift Testing (`@Test`, `#expect`).
- Shared components: `ios/Kit/Sources/CodyncUI/Controls.swift` + `Chrome.swift` (`.codyncSheet`, `ScreenHeader`, `.textPrompt`, `ToggleStyle.codync`) and CodyncKit's `Design/` (`ModalHeader`, `IconButton`, `CardSection`, `Spinner`; shared with the share extension).
- System by exception, as specified in [UI conventions](../docs/design/ui-conventions.md): BotsTab, ChatView, the thread pages (ThreadChatView, NewThreadView), the Browser pages (BrowserManager), the folder picker (FolderPicker: a `NavigationStack` in its sheet, a searchable `List`, Cancel / Use this folder in the bar) and the model panel's bar (ModelPanel) use native navigation/toolbar items and automatic back navigation, for system Liquid Glass; the root keeps its tabs in the system `TabView` under a [row of our own](../docs/design/ui-conventions/phone-navigation.md#the-row-of-tabs); BotListView is a `List` with its styling removed and UsageView a grouped `List`, for system drag-to-reorder; a group's page (GroupPage) is a grouped `List` in UsageView's look. Keep system authentication and widget containers native.
- **Menus are always the system ones**: tap menus through `DropdownMenu`/`ChoicePicker` (native `Menu`), long-press through `.contextActions` (native `contextMenu`). Never hand-build a dropdown: a custom overlay lands in the wrong place (sheets, scroll views, the composer's + menu).
- **Confirmations and notices are the system ones**: `.confirmation` (system action sheet) and `.notice` (system alert) in `SystemDialogs.swift`; the custom card stays only for a text field (`.textPrompt`). `.codyncSheet` presents the system sheet (grabber, swipe down) in a `NavigationStack` of its own, whose system bar holds the sheet's corner buttons: `ModalHeader` puts the system Close (`role: .close`) leading, the title in the middle and its actions trailing as system glass buttons.
- `iOS Dev` scheme to develop, `iOS` for production; edit `apps/project.yml` and run `xcodegen generate --spec apps/project.yml`, never `project.pbxproj` nor `CURRENT_PROJECT_VERSION`.
- In the main checkout, Apple builds go through `tools/xcodebuild.sh` ([shared compile cache](../docs/guides/xcode-build-cache.md)) to `build/dd` only (no other `-derivedDataPath`, no copies in scratchpads, `/tmp` or Xcode's DerivedData). A git worktree may keep its own single build inside that worktree.

## Android

- Screens use the `design` module (glass, sheets, menus, controls: `CodyncSheet`, `ModalHeader`, `ConfirmationDialog`, `NoticeDialog`, `TextPrompt`, `DropdownMenu`, `contextActions`, `Controls.kt`, `Text`, `Symbol` for SF Symbol names), never Material widgets. Its confirmations and notices draw the same look as the iPhone's system ones. Never hand-build a dropdown.

## Desktop

- Strict TypeScript, two-space indentation, `kebab-case.ts`; state in `Observable` models (`src/renderer/store/`), host calls through the `window.codync` bridge (`src/shared/ipc.ts`), main-process code in `src/main/`; views style through `Text`, `HStack`/`VStack` and theme tokens, with no static inline styles ([desktop styles](../docs/guides/desktop-styles.md)). Tests: `node --test`.
- Shared components: `desktop/src/renderer/components/` (`Sheet`, `Dialog`, `AnchoredMenu`, `ModalHeader`, `Controls.tsx`, `Icon` for SF Symbols). The menu bar/tray menu is the system menu.
- `cd apps/desktop && npm ci && npm run dev` to develop and e2e (renderer reloads on save, restart it after `src/main` or preload changes; nothing packaged or signed). In a linked worktree it runs a [sandbox](../docs/guides/dev-app.md#worktree-sandboxes) beside the main checkout's Codync Dev (own host build, port and data); `--sandbox` does the same from the main checkout when another session's Codync Dev is running. In the main checkout, after a host change run `node tools/native-host.mjs dev` there first: `npm run dev` prefers that build over `host/target/debug`.
- Package `npm run dist:mac:dev` (about 45 s) only for what an unpackaged run lacks (the bundled host install, Codync Screen / computer use, system permissions); `dist:*:main` (universal, timestamped, minutes) only to check the production app. CI: `npm run typecheck && npm run lint && npm test` and the Playwright suite ([in CI](../docs/guides/test-stack/desktop.md#desktop-e2e-in-ci)).

## Builds and environments

- `iOS Dev` / desktop `dist:*:dev` use the isolated Codync Dev app; `iOS` / `dist:*:main` retain production identities; stop only the variant being rebuilt: [Dev app isolation](../docs/guides/dev-app.md).
- **Kill the old build first**: always stop the old desktop app, host and iPhone process of the variant being rebuilt before running a new build (old host = old protocol, old app = old UI): [desktop app](../docs/guides/development.md#desktop-app), [iOS app](../docs/guides/development.md#ios-app). Keep only the latest build; delete any older Codync build right away, so macOS never launches a stale copy.
- iPhone and Android build and test commands: [component checks](../docs/guides/development.md#component-checks). End-to-end: [what a change runs](../docs/guides/test-stack.md#what-a-change-runs).
