#!/usr/bin/env node
// Repository rules no language linter reaches (docs/guides/clean-code.md#lint-rules), as fast `git grep` checks over
// tracked files. Each message names the fix. `--staged` checks only the files the commit changes, as the index holds
// them (a merge: only those that differ from both sides), and adds the checks that read the staged diff; the
// pre-commit hook runs it that way, CI over the whole tree.
import { execFileSync } from 'node:child_process'
import { existsSync, lstatSync, readFileSync, realpathSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { changedFiles } from './after-code-change/plan.mjs'
import { savesCache } from './ci-caches.mjs'
import { docsLinks, docsPages, LINE_LIMIT, LONG_PAGES, TOKEN_LIMIT } from './docs-pages.mjs'
import { docsPlans } from './docs-plans.mjs'
import { PACKAGE_CHECKS_OFF } from './hooks/bash-guard.mjs'
import { interfaceText } from './interface-text.mjs'
import { MEDIA_FIX, isMedia, mediaProblem } from './media-check.mjs'
import { PHONES, phoneDesignValues, phoneTokens } from './phone-design-values.mjs'
import { phoneTextFit } from './phone-text-fit.mjs'
import { GUIDE as SIZE_GUIDE, prSize, sizeNote } from './pr-size.mjs'
import { tmpFolder } from './tmp-folder.mjs'
import { GUIDE as MANUAL_GUIDE, manualBehind, manualMap } from './user-docs.mjs'

/** What a flow never waits for: notices that show for a moment (iOS `ImageViewer`'s `Copied`, the copy buttons' label). */
const MAESTRO_TRANSIENT = ['Copied', "Couldn't copy image"]
/** The shortest `extendedWaitUntil` for something to show. */
const MAESTRO_MIN_WAIT_MS = 10000
/** The commands that don't act on the phone. Maestro counts a wait's timeout from the last one that did. */
const MAESTRO_LOOKS = ['extendedWaitUntil', 'assertVisible', 'assertNotVisible', 'takeScreenshot']

/** The checks. `grep` ones list `path:line:text` matches of `pattern` in `paths`; `run` ones return findings. `staged`: only
 * on a commit. `described`: a pull request's description can answer it, so only CI, which has one, fails on it. */
export const CHECKS = [
  {
    name: 'docs-raw-prompt',
    run: docsRawPrompt,
    message: 'Remove private prompts and chat excerpts from docs. Write the behavior and rationale directly and use synthetic examples.',
  },
  {
    name: 'docs-pages',
    run: (src) => docsPages(src),
    message: `A page in docs/ opens with a frontmatter \`description: Read when …\`, stays under ${TOKEN_LIMIT} tokens (an estimate: four characters each, a Chinese one a token) and ${LINE_LIMIT} lines, and over 100 lines opens with its contents (\`node tools/docs-pages.mjs --contents <page>\` writes them). A page about to pass a limit becomes an overview that links its detail pages, docs/guides/<page>/<topic>.md, one level and no deeper. A page in ${LONG_PAGES} is older than the limits: it may gain a link and no more, so what you add goes on a detail page (docs/guides/writing-docs.md).`,
  },
  {
    name: 'docs-links',
    run: (src) => docsLinks(src),
    message: 'Point the link or mention at the page and heading that hold the text now (a moved section: `git log -S"<its heading>" -- docs`), and give a page no other leads to a row in the table of the page above it (docs/guides/writing-docs.md).',
  },
  {
    name: 'docs-plans',
    run: (src) => docsPlans(src),
    message: 'A plan has one shape: `status` and `updated` in its frontmatter, then the sections Goal, Decided, Parts, Open decisions and Not doing; built or dropped, it moves to docs/archive/. `node tools/docs-plans.mjs --new <name> "<Title>"` starts one, `--archive <name> built|dropped` moves one with its links, `--index` writes the lists (docs/guides/writing-docs/plans.md).',
  },
  {
    name: 'manual-map',
    run: (src) => manualMap(src),
    message: `Keep the tables of ${MANUAL_GUIDE} whole: every page of the user manual has a row, and every page of docs/features/ stands in the *Docs* column of the manual page that tells users the same, or in the table of what the manual leaves out with the reason users needn't read about it (${MANUAL_GUIDE}#pages-and-their-sources).`,
  },
  {
    name: 'manual-behind',
    described: true,
    run: (src) => manualBehind(src),
    message: `These docs pages say something else now, and none of the manual pages (codync.dev/docs) that tell users about it changed. Read the whole manual page named against everything this pull request changes, not only the sentence that differs: what a user sees, does or runs into differently goes there, in the same pull request. Nothing to change there (it says so already, it is internal, a typo)? Write that on a line of its own under *Notes* in the pull request's description: \`Manual: N/A: <what changed, and why users needn't read about it>\`. Saving the description runs this check again (${MANUAL_GUIDE}#the-check).`,
  },
  {
    name: 'pr-size',
    described: true,
    run: (src) => prSize(src),
    message: `This pull request changes more code than one review can hold. Split it into a chain of parts that each work, are tested and merge alone, in the order they depend on each other: the groundwork first (types, storage, a refactor that changes nothing users see), then the behavior, then each client; keep a half-built feature out of reach until its last part. Every part gets built; a part that waits for the one before it opens into that one's branch, so its diff shows only its own changes. How: ${SIZE_GUIDE}. Only when no part of it could merge alone, write why on a line of its own under *Notes* in the description: \`Size: N/A: <why it can't be split>\`. Saving the description runs this check again. Tests, docs, generated files and translations don't count.`,
  },
  {
    name: 'tracing-error-format',
    // `error = %e`, `err = ?e`, and the shorthand `%error` / `?e` as a macro argument.
    pattern: String.raw`(^|[^A-Za-z_])(error|err|e) = (%|\?[A-Za-z_])|[(,]\s*[%?](e|err|error)\s*[,)]`,
    paths: ['host/*.rs'],
    message: 'Log an error as `error = format!("{e:#}")`: `%e` / `?e` drop anyhow\'s context chain (host/AGENTS.md, Rust; docs/guides/logging.md).',
  },
  {
    name: 'prompt-as-argument',
    // The flags that take a prompt itself; their file forms (`…-prompt-file`) are the fix.
    pattern: '"--(append-)?(subagent-)?system-prompt(=|")',
    paths: ['host/*.rs'],
    message: 'Give Claude Code a prompt in a file (`launch::files`, `--append-system-prompt-file`), never as an argument: Windows starts no `.cmd` with a line break in one and no command line past 32,767 characters (docs/architecture/native-adapters.md#launch-files).',
  },
  {
    name: 'tmp-folder',
    run: (src) => tmpFolder(src),
    message: 'Windows has no `/tmp`, so what counts on it passes on macOS and Linux and fails in the final run. In a test, a folder that has to be there is `folder()` (`crate::chat::calls::context::tests`; in a crate `std::env::temp_dir()`), and one nothing looks for is `/nowhere`, which no system has. Code for macOS and Linux alone may use it: `#[cfg(unix)]` (docs/guides/test-stack/host-tests.md#a-tests-folder).',
  },
  {
    name: 'screen-linux-crates-stand-alone',
    pattern: '^[^#]*workspace[[:space:]]*=[[:space:]]*true',
    paths: ['host/crates/computer/Cargo.toml', 'host/crates/screen-protocol/Cargo.toml'],
    message: 'Write it out in this manifest: apps/screen-linux builds on this crate, and Dependabot reads it there without the workspace above, so one inherited setting stops every update of apps/screen-linux (docs/guides/dependency-updates.md).',
  },
  {
    name: 'agent-outside-fallback',
    // `start_agent(`, not `restart_agent(`.
    pattern: String.raw`(^|[^A-Za-z_])start_agent\(|Acp::spawn(_shimmed)?\(`,
    // Where the two ways down the chain start their agents, the start itself, the sign-in and model checks (an
    // exception the page below names), and tests that start a fake agent on its own.
    paths: ['host/src/*.rs', ':(exclude)host/src/agent/bot/session.rs', ':(exclude)host/src/chat/oneshot.rs', ':(exclude)host/src/agent/bot/launch.rs',
      ':(exclude)host/src/agent/auth/agent.rs', ':(exclude)host/src/agent/auth/proxied.rs', ':(exclude)host/src/agent/bot/mod.rs', ':(exclude)host/src/agent/bot/updates.rs'],
    message: 'Run the agent on the bot\'s fallback chain, never by starting it here: a turn of a bot, a thread or a side session through its actor (`Cmd`), a one-shot job through `chat::oneshot::one_shot` with `fallback::jobs::Jobs`. A new exception needs a reason on docs/features/agent-fallback/every-place.md.',
  },
  {
    name: 'local-key',
    run: (src) => LOCAL_KEY.flatMap(({ pattern, paths }) => unexcused(src, pattern, paths, 'local-key-ok:')),
    message: 'A call to a host on this computer goes through what asks the system first whose program has the port: `local_api::Key` (commands, tool servers, the terminal). Nothing else reads the data folder\'s `token` or writes its header. A key of another service, or a command that shows the token, says so with `// local-key-ok: <reason>` on its line or the line above (docs/architecture/connections/on-one-computer.md#who-asks).',
  },
  {
    name: 'maestro-transient-text',
    // POSIX classes: git grep's -E has no `\s`.
    // Quoted or not, alone or in a regex (`".*Copied.*"`), with a trailing comment or none.
    pattern: `^[[:space:]]*(-[[:space:]]*)?(assertVisible|visible|text|tapOn):[[:space:]]*["']?(\\.\\*)?(${MAESTRO_TRANSIENT.join('|').replaceAll("'", '.')})(\\.\\*)?["']?[[:space:]]*(#.*)?$`,
    paths: ['apps/maestro/*.yaml'],
    message: 'A Maestro flow never waits for a notice that shows for a moment ("Copied" lasts 1.5 s, less than one screen read on a busy CI phone): check what the action did instead, such as pasting what was copied (docs/guides/test-stack/flaky.md).',
  },
  {
    name: 'maestro-by-hand',
    pattern: '^#.*[^[:alnum:]./-]maestro (--[a-z]|test |…)',
    paths: ['apps/maestro/*.yaml'],
    message: 'A flow\'s header starts it with `node tools/maestro-run.mjs --flows <file>.yaml`, never with `maestro` itself: that one is another version, waits for nobody and shares its ports and home folder with the runs beside it (docs/guides/test-stack/maestro.md#several-runs-at-once). What the flow needs goes on a `# maestro-run:` line, such as `# maestro-run: -e TASK_AGENT="$PWD/host/tests/fixtures/work_agent.py"`.',
  },
  {
    name: 'maestro-short-wait',
    run: (src) => maestroShortWaits(src),
    message: `A Maestro \`extendedWaitUntil\` for something to show gives it at least ${MAESTRO_MIN_WAIT_MS} ms of its own: it returns as soon as it shows, and a CI phone takes several times longer than this Mac. Right after another wait its timeout is that one's plus its own time: Maestro counts both from the last action before them. A probe that may find nothing is \`optional: true\`; a shorter wait the flow needs says why on a \`wait-ok: <reason>\` comment in its block or the line above (docs/guides/test-stack/flaky.md).`,
  },
  {
    name: 'maestro-first-link',
    run: (src) => maestroFirstAfterStart(src, /^\s*-\s+openLink\b/),
    message: 'A Maestro flow that has just started the app opens a link with `runFlow: subflows/open-link.yaml`, whose FROM waits until the app shows its page: iOS gives an app 10 seconds to take a link, a CI phone may need longer to start it, and `optional: true` doesn\'t cover the error that follows (docs/guides/test-stack/maestro.md#writing-maestro-flows).',
  },
  {
    name: 'maestro-first-tap',
    run: (src) => maestroFirstAfterStart(src, /^\s*-\s+tapOn:.*\$\{/),
    message: 'A Maestro flow that has just started the app waits for the bot or group it made before tapping it: `runFlow: subflows/bot-list.yaml` starts the app and waits for the bot in `output.bot`, `subflows/show-bots.yaml` waits for the row its `ROW` names. The list comes once the app has reached its computer, and a tap alone looks for 17 seconds (docs/guides/test-stack/flaky.md).',
  },
  {
    name: 'maestro-own-start',
    run: (src) => maestroOwnStart(src),
    message: 'A Maestro flow starts the app with `runFlow: subflows/start-app.yaml`, or with `subflows/bot-list.yaml`, which waits for its bot too; it has a `launchApp` of its own only to give the app arguments, permissions or a state. How the app starts and where it lands is written once (docs/guides/test-stack/maestro.md#writing-maestro-flows).',
  },
  {
    name: 'maestro-rating-window',
    run: (src) => maestroRatingWindow(src),
    message: 'A Maestro flow that sends from the message box starts the iPhone app with the argument `"-reviewInvitationOff": true`: the App Store\'s rating window comes up after a few messages on that phone, whichever flow sent them, and covers what the flow taps next. `runFlow: subflows/start-app.yaml` starts it so (docs/features/review-invitation.md#testing).',
  },
  {
    name: 'maestro-centered-row',
    run: (src) => maestroCenteredRows(src),
    message: 'A Maestro flow scrolls down to a row of a bot\'s details with `runFlow: subflows/show-rows.yaml` (FIRST and LAST), not with `centerElement: true`: on the iPhone centering swipes on by 60% of the screen and can leave the row behind the page\'s pinned tabs, where the tap hits the tabs. Which rows it hits changes with the page\'s length (docs/guides/test-stack/maestro.md#writing-maestro-flows).',
  },
  {
    name: 'maestro-typed-letters',
    run: (src) => maestroTypedLetters(src),
    message: 'Make the tag of digits, `String(Math.random()).slice(2, 6)`: Android\'s keyboard takes random letters a flow types for a misspelled word (`f6qy` became `F6qy`, `io` became `so`), and the flow then looks for a name nothing has.',
  },
  {
    name: 'package-checks-off',
    pattern: PACKAGE_CHECKS_OFF,
    // Where the names are listed and tried.
    paths: ['.', ':(exclude)tools/hooks/bash-guard.mjs', ':(exclude)tools/hooks/bash-guard-test.mjs', ':(exclude)tools/repo-lint-test.mjs'],
    message: 'Leave Xcode\'s and SwiftPM\'s checks on package code on: a plugin or macro runs code on the computer that builds. Read what it runs, list it in tools/swift-plugins.json, and run tools/trust-swift-plugins.py before the build (tools/xcodebuild.sh does): docs/guides/dependency-updates.md#package-plugins.',
  },
  {
    name: 'encoded-powershell',
    pattern: 'Encoded(Command|Arguments)',
    paths: ['apps/desktop', 'host', 'packaging'],
    message: 'Antivirus software can take a program that starts PowerShell with an encoded command for malware and remove it (#264). Call the Windows API (windows-sys, windows-registry), or pass the script as it is with `-Command`, its strings in single quotes.',
  },
  {
    name: 'suppress-reason',
    run: (src) => suppressWithoutReason(src),
    message: 'Say why on a `//` comment on the same line or the line above the @Suppress / @SuppressLint (docs/guides/clean-code.md#lint-rules).',
  },
  {
    name: 'fixed-sleep',
    run: (src) => fixedSleep(src),
    message: 'An e2e wait is triggered by an event, never by time: poll the condition with a timeout (Playwright `expect.poll` / `toPass`, Maestro `extendedWaitUntil`, shell `until <check>; do …; done` under `timeout`, Kotlin `waitUntil(timeoutMs) { … }`, a Node `until(check, ms)`). A sleep that is the poll interval of such a loop, or a duration the product itself needs, says why on a `sleep-ok: <reason>` comment on its line or the line above (docs/guides/test-stack/flaky.md).',
  },
  {
    name: 'ci-polling',
    run: (src) => ciPolling(src),
    message: 'Tell agents to wait for CI with `python3 tools/pr-gate.py <pr> --watch --approve-ci <sha>` (one run: `--run <id> --watch`), rerunning the `rerun=` command it prints on exit 2: `gh pr checks --watch`, `gh run watch`, a bare `gh event listen`, a `sleep` of 30 s or more and the gate\'s old `--wait` wake the model for nothing (docs/guides/clean-code.md#waiting-for-ci). A line that must name one (the rule itself) says why with `watch-ok:` on it or the line above.',
  },
  {
    name: 'cache-read-only',
    run: (src) => savesCache(src),
    message: "A CI job reads caches and saves none: one a pull request saves helps no other run and pushes the shared ones out of the repository's 10 GB. `Swatinem/rust-cache` gets `save-if: false` and the `shared-key` of one rust-cache.yml saves, `setup-gradle` gets `cache-read-only: true`, `setup-uv` gets `enable-cache: false`, any other setup action no `cache:` (npm installs as fast without), and `actions/cache` becomes `actions/cache/restore`. What is worth sharing is saved in rust-cache.yml (docs/guides/test-stack/ci-caches.md#adding-one).",
  },
  {
    name: 'long-wait',
    run: (src) => unexcused(src, LONG_WAIT, WAIT_RULE_PATHS, 'watch-ok:'),
    message: 'Tell agents to run what may take longer than 4 minutes as `python3 tools/run-long.py --limit <seconds> -- \'<command>\'`, not under `timeout <seconds>` in the foreground: the wait outlives a workflow step\'s 5-minute prompt cache, and tools/hooks/bash-guard.mjs refuses it (docs/guides/clean-code.md#waiting-for-anything-else).',
  },
  {
    name: 'agent-file-length',
    run: (src) => tooLong(src, ['AGENTS.md'], 110),
    message: 'AGENTS.md holds only rules needed on every task: move reference detail into docs/ and leave a one-line pointer (AGENTS.md, keeping this file short).',
  },
  {
    name: 'agent-file-size',
    run: (src) => agentFileSizes(src),
    message: 'Every session of every agent carries AGENTS.md, and Codex cuts the files from the root down to a folder at 32 KiB together: move a rule for one part of the repository into that folder\'s AGENTS.md, and reference detail into docs/ with a one-line pointer (AGENTS.md, keeping this file short).',
  },
  {
    name: 'no-claude-md',
    run: (src) => src.list(['CLAUDE.md', '**/CLAUDE.md']),
    message: 'Write agent rules in AGENTS.md, not CLAUDE.md: Claude Code and Codex both read AGENTS.md, and a CLAUDE.md in a folder makes Claude Code ignore the AGENTS.md beside it (AGENTS.md, keeping this file short).',
  },
  {
    name: 'skill-copies',
    run: (src) => skillCopies(src),
    message: 'The ChatGPT app copies each skill of `.claude/skills` into `.agents/skills` of every checkout it knows, where an untracked copy keeps a finished worktree from being cleaned up. A skill for Claude Code alone gets a line `/.agents/skills/<name>/` in `.gitignore`; a skill of ours in `.agents/skills`, once added to git, has none, or git would leave its files out without a word (docs/guides/dev-app/cleaning-up.md#copies-other-apps-make).',
  },
  {
    name: 'agent-brands',
    run: (src) => drift(src, BRAND_TABLES),
    message: "Keep the agents' brand tables the same (ids, colors, gradient stops and directions) in desktop `components/agent-brands.ts`, CodyncKit `Design/AgentBrand.swift` and Android `AgentIcon.kt`, each row written like the table's others (docs/design/visual-language.md#agent-logos).",
  },
  {
    name: 'design-scale',
    run: (src) => [...drift(src, SPACING_TABLES), ...drift(src, RADIUS_TABLES)],
    message: "Keep the design's spacing steps and corner radii the same in the visual language's tables (Spacing, Shape) and in every client's tokens (desktop `styles/theme.css` and the type `Space` in `lib/design-values.ts`, CodyncKit `Design/DesignValues.swift`, Android `design/DesignValues.kt`). A new step needs a job that repeats on every client and that no neighbour does (docs/design/visual-language.md#spacing).",
  },
  {
    name: 'design-values',
    run: (src) => phoneDesignValues(src),
    message: "In the phones' views a padding, margin or gap is a step of `Space`, a corner one of `Radius`, a text's size a text style and a color a token of `Palette`; `node tools/phone-design-values.mjs --fix` writes a number that a token holds as that token. Something only drawn, or a size the system sets, says so with `// design-value-ok: <reason>` on its line or the line above (docs/design/visual-language.md#what-is-checked).",
  },
  {
    name: 'text-fit',
    run: (src) => phoneTextFit(src),
    message: 'A text on the phones never lies over its neighbours or out of its box: one line that ends in "…" for what someone named, wrapping for what the app says. What is wider than its place on purpose, as code that scrolls sideways, says so with `// text-fit-ok: <reason>` on its line or the line above (docs/design/visual-language/text-that-fits.md).',
  },
  {
    name: 'interface-text',
    run: (src) => interfaceText(src),
    message: "Every text a person sees or hears in the phone apps and the terminal goes through the translator, as a phrase of the ten catalogs in `CodyncKit/Resources/Languages/`: `tr(\"…\")` on Android (`translator()(\"…\")` where nothing is composed) and in the terminal (`keys(\"↵ open · esc close\")` for a line of keys), `L10n.tr(\"…\")` on iPhone, and what is filled in after that (`fill(tr(\"… {host}\"), \"host\" to name)`, `L10n.fill(L10n.tr(\"… {host}\"), [\"host\": name])`, `fill(&tr(\"… {host}\"), &[(\"host\", name)])`), but a reason or an error of the computer's before it (`tr(fill(\"… {reason}\", \"reason\" to why))`). What the host, a screen helper or the cloud says to a person is a phrase too, line by line; an error only whoever works on the code reads starts in lower case and has no period. A new phrase goes in all ten. A name, a command, sample data or what only an agent reads says so with `// interface-text-ok: <reason>` on its line or the line above, in the host above its function, list or statement too (docs/guides/localization.md#what-is-checked).",
  },
  {
    name: 'app-format',
    run: (src) => systemFormats(src),
    message: "What the system writes (a date, a time, a number, a size) follows the app's language, which can be another one than the computer's or the phone's: write it with `AppFormat` (CodyncKit `AppFormat.swift`, Android `design/AppFormat.kt`), the desktop's `appFormat` (`shared/app-format.ts`) or the terminal's `view::time`, or give the call a `locale` that comes from there (Android's `ofLocalizedTime` doesn't know the phone's 24-hour setting either: `AppFormat.time`). Text that is read, or the same in every language, says so with `// app-format-ok: <reason>` on its line or the line above (docs/guides/localization.md#dates-times-and-numbers).",
  },
  {
    name: 'prompt-format',
    run: (src) => promptFormat(src),
    message: "Text the host adds to an agent prompt is built by `crate::prompt` as XML tags: `Element::new(Tag::…)` with `.ours()` for Codync's own words and `.data()` for outside ones, `prompt::note(NoteKind::…)` for a note; no `[Codync: …]`, `[Task]`, `«…»` or other bracket header, and no Codync tag written by hand. A new purpose gets a `Tag` (docs/architecture/prompt-format.md).",
  },
  {
    name: 'analytics-catalogue',
    run: (src) => analyticsCatalogue(src),
    message: 'Keep docs/reference/analytics-events.md and the code that sends events in step: a new event gets its row (who sends it, when, its properties) in the same change, a removed one loses its row, and every event the desktop app reports through `track` is an `analytics::Reported` variant in host/src/analytics/reported.rs, else the host refuses it and it never reaches PostHog (docs/features/analytics.md#adding-a-feature).',
  },
  {
    name: 'hidden-unicode',
    run: (src) => src.grep(HIDDEN_UNICODE, ['.'], ['-I'], '-P').map(escapeHidden),
    message: 'Take out the invisible or reordering character (zero-width space, bidi override or isolate, word joiner, BOM, tag character): it hides or reorders text a reviewer reads (trojan source). Write it as an escape (`\\u202e`) where code needs one (docs/guides/security-check.md#tools).',
  },
  {
    name: 'secret-files',
    run: (src) => src.list(SECRET_FILES).filter((file) => !/(^|\/)\.env(\.[\w-]+)?\.example$/.test(file)),
    message: 'Unstage the file: .env files, private keys, keystores, provisioning profiles and token files stay out of git (local secrets live in the git-ignored .env.<env>, docs/reference/secrets.md). A template is named .env.<env>.example.',
  },
  {
    name: 'committed-media',
    run: (src) => src.list(['**']).filter(isMedia).flatMap((file) => mediaProblem(file, src.size(file)) ?? []),
    message: MEDIA_FIX,
  },
  {
    name: 'tool-test-git',
    run: (src) => toolTestGit(src),
    message: "A tool test's git runs in its scratch repository only: clear the GIT_* variables a git hook sets (GIT_DIR, GIT_INDEX_FILE, …) from the test's environment or pass git a cleared env, else `git -C <scratch>` still acts on the real repository; and give commits their identity with `-c user.name=… -c user.email=…` or GIT_AUTHOR_*/GIT_COMMITTER_*, never `git config user.*` (docs/guides/test-stack/host-tests.md#tests-never-touch-the-real-repository).",
  },
  {
    name: 'build-number',
    staged: true,
    run: (src) => src.stagedDiff(['apps/project.yml', '*.pbxproj'])
      .filter((line) => /^[+-](?![+-]{2} ).*CURRENT_PROJECT_VERSION/.test(line)),
    message: 'Leave CURRENT_PROJECT_VERSION alone: Xcode Cloud sets the iOS build number. Bump the version with tools/bump-version.py (docs/guides/versioning.md).',
  },
]

const SUPPRESS = String.raw`@Suppress(Lint)?\(`

/**
 * Zero-width space, bidi embeddings, overrides and isolates, invisible operators and word joiner, BOM, and tag
 * characters, as UTF-8 bytes (git's PCRE runs without UTF mode). Joiners (U+200C/D: emoji, Indic and Persian text)
 * and the LRM/RLM marks (RTL text) are left alone: they don't reorder or hide code.
 */
const HIDDEN_UNICODE = String.raw`\xE2\x80[\x8B\xAA-\xAE]|\xE2\x81[\xA0-\xA4\xA6-\xA9]|\xEF\xBB\xBF|\xF3\xA0[\x80\x81]`
/** A finding line with its hidden characters written out, so the log shows where they are. */
const escapeHidden = (line) => line.replace(/[\u200b\u202a-\u202e\u2060-\u2064\u2066-\u2069\ufeff]|\udb40[\udc00-\udc7f]/g,
  (c) => `\\u{${c.codePointAt(0).toString(16)}}`)
/** File names that hold secrets: env files, private keys and certificates, keystores, profiles and token files. */
const SECRET_FILES = ['.env', '.env.*', '.dev.vars', '*.pem', '*.p8', '*.p12', '*.pfx', '*.key', '*.ppk', '*.jks', '*.keystore',
  '*.mobileprovision', 'id_rsa', 'id_dsa', 'id_ecdsa', 'id_ed25519', 'token', '*.token', 'credentials.json', 'service-account*.json']
  .map((name) => `**/${name}`)

// Match explicit attribution and transcript markers. An XML tag in a syntax reference is fine.
// Report locations only so private text never gets copied into CI output.
function docsRawPrompt(src) {
  const markers = [
    `(owner|maintainer)['’]s (own )?(words|prompt|request)([ :：(*]|$)`,
    `^[#>*[:space:]-]*(the )?user['’]s (words|prompt)[* ]*[:：]`,
    '^[>[:space:]]*(user|owner|maintainer)[ ]*[:：][ ]+',
    '^[>[:space:]]*(使用者|用戶|用户)(說|说|原文|指令)[ ]*[:：]',
    '^[#>*[:space:]-]*((raw|original|verbatim) (user )?prompt|原始(指令|提示詞|[ ]*prompt)|使用者原話)([ *：:(]|$)',
    '(owner|maintainer|user)( (said|asked|wrote)[ ]*[:：]?|[ ]*[:：])[ ]*["“「]',
    '(decided|owner|maintainer)[ ,:()0-9-]*「',
    '^[>[:space:]]*<(user_message|user_words|task_brief|passed_on)([[:space:]>]|$)',
  ]
  return src.grep(markers.join('|'), ['docs/*.md', 'docs/*.mdx', 'docs/*.markdown'], ['-i']).map((hit) => hit.replace(/(:\d+):.*/, '$1'))
}

/** The bracket headers and quote marks the host's prompts used before `host/src/prompt` (docs/architecture/prompt-format.md). */
const PROMPT_LEGACY = String.raw`\[Codync[: ]|\[Task\]( [A-Za-z"\\{]|["\\]|$)|«|»|\[The user|\[Your chat|\[Group chat|\[Attached files|\[sent files|\[Selected:|\[codync-network\]|\[Login for|\[Connection setup`
/** Where prompt text is written: the host, its crates and the fake agents that read it. */
const PROMPT_PATHS = ['host/src/*.rs', 'host/crates/*.rs', 'host/tests/fixtures/*.py']
/** Where tags may be written. `host/src/prompt` is the builder; `codync-mem` is published on its own and can't depend
 * on the host, so its compaction frames its own `<handoff>`; `prompt_tags.py` is how the fake agents read the tags
 * (and fail a prompt in the old format). */
const PROMPT_OWN = ['host/src/prompt/*', 'host/crates/memory/src/compaction.rs', 'host/tests/fixtures/prompt_tags.py']
/** The tag names, read from the `Variant => "name",` lines of `tag.rs`'s `tags!` list. */
const PROMPT_TAGS = 'host/src/prompt/tag.rs'
const promptTags = (src) => [...src.read(PROMPT_TAGS).matchAll(/^\s*[A-Z]\w* => "([a-z_]+)",$/gm)].map((m) => m[1])
/** Old-format prompt lines and hand-written tags; comment lines aside. */
const promptFormat = (src) => {
  if (!src.exists(PROMPT_TAGS)) return []
  const tags = promptTags(src)
  if (!tags.length) return [`${PROMPT_TAGS}: no tag names read from its tags! list`]
  const pattern = `${PROMPT_LEGACY}|</?(${tags.join('|')})([ >/]|$)`
  const paths = [...PROMPT_PATHS, ...PROMPT_OWN.map((own) => `:(exclude,glob)${own}`)]
  return src.grep(pattern, paths).filter((line) => {
    const [, , text] = line.match(/^(.+?):\d+:(.*)$/) ?? []
    return text !== undefined && !/^\s*(\/\/|#|\*)/.test(text)
  })
}

/** The analytics catalogue: every event has a row in one of its `| Event |` tables. */
const ANALYTICS_CATALOGUE = 'docs/reference/analytics-events.md'
/**
 * Where each sender names its events, and how a name is written there. `mentioned`: the catalogue names it in prose
 * (the website's section), not in a table row.
 */
const ANALYTICS_SENDERS = [
  { file: 'host/src/analytics/event.rs', name: /Self::\w+ => "([a-z0-9_]+)"/g },
  { file: 'apps/desktop/src/shared/analytics.ts', name: /event: '([a-z0-9_]+)'/g },
  { file: 'apps/desktop/src/main/analytics.ts', name: /send\('([a-z0-9_]+)'/g },
  { file: 'apps/ios/Kit/Sources/CodyncKit/Analytics/AnalyticsEvent.swift', name: /case \.\w+(?:\([^)]*\))?: "([a-z0-9_$]+)"/g },
  { file: 'apps/android/app/src/main/kotlin/com/codync/android/AnalyticsEvent.kt', name: /AnalyticsEvent\("([a-z0-9_$]+)"\)/g },
  { file: 'cloud/src/analytics.ts', name: /event: "([a-z0-9_]+)"/g },
  { file: 'web/app/analytics.tsx', name: /event: "([a-z0-9_]+)"/g, mentioned: true },
]
/** What the host's `track` accepts (`analytics::Reported`): the desktop's events must each be one of its variants. */
const ANALYTICS_REPORTED = 'host/src/analytics/reported.rs'
const ANALYTICS_DESKTOP = 'apps/desktop/src/shared/analytics.ts'
const snakeCase = (name) => name.replace(/([a-z0-9])([A-Z])/g, '$1_$2').toLowerCase()
/** The first-column names of the catalogue's `| Event | …` tables. */
const catalogueRows = (text) => {
  const rows = new Set()
  let inTable = false
  for (const line of text.split('\n')) {
    if (/^\| Event \|/.test(line)) inTable = true
    else if (!line.startsWith('|')) inTable = false
    else if (inTable) {
      const name = line.match(/^\| `([a-z0-9_$]+)` \|/)?.[1]
      if (name) rows.add(name)
    }
  }
  return rows
}
/** Events a sender names that the catalogue lacks, catalogue rows no sender names, and desktop events `track` refuses. */
const analyticsCatalogue = (src) => {
  const paths = [ANALYTICS_CATALOGUE, ANALYTICS_REPORTED, ...ANALYTICS_SENDERS.map((sender) => sender.file)]
  if (!src.exists(ANALYTICS_CATALOGUE) || !src.files(paths).length) return []
  const catalogue = src.read(ANALYTICS_CATALOGUE)
  const rows = catalogueRows(catalogue)
  const findings = []
  const named = new Map()
  for (const { file, name, mentioned } of ANALYTICS_SENDERS) {
    if (!src.exists(file)) {
      findings.push(`${file}: gone; point ANALYTICS_SENDERS in tools/repo-lint.mjs at where its events are named now`)
      continue
    }
    const names = [...src.read(file).matchAll(name)].map((m) => m[1])
    named.set(file, names)
    if (!names.length) findings.push(`${file}: no event names read; update its pattern in ANALYTICS_SENDERS`)
    for (const event of names) {
      const listed = rows.has(event) || (mentioned && catalogue.includes(`\`${event}\``))
      if (!listed) findings.push(`${ANALYTICS_CATALOGUE}: no row for \`${event}\`, which ${file} sends`)
    }
  }
  const sent = new Set([...named.values()].flat())
  for (const event of rows) if (!sent.has(event)) findings.push(`${ANALYTICS_CATALOGUE}: \`${event}\` has a row, but nothing sends it`)
  if (src.exists(ANALYTICS_REPORTED) && named.has(ANALYTICS_DESKTOP)) findings.push(...trackRefusals(src, named.get(ANALYTICS_DESKTOP)))
  return findings
}
/** The desktop events the host's `track` refuses: those that aren't an `analytics::Reported` variant. */
const trackRefusals = (src, desktopEvents) => {
  const reported = src.read(ANALYTICS_REPORTED)
  const start = reported.indexOf('pub enum Reported {')
  const body = start < 0 ? '' : reported.slice(start, reported.indexOf('\n}\n', start))
  const accepted = new Set([...body.matchAll(/^ {4}([A-Z]\w*)\b/gm)].map((m) => snakeCase(m[1])))
  if (!accepted.size) return [`${ANALYTICS_REPORTED}: no \`Reported\` variants read`]
  return [...new Set(desktopEvents)]
    .filter((event) => !accepted.has(event))
    .map((event) => `${ANALYTICS_DESKTOP}: \`${event}\` isn't an \`analytics::Reported\` variant, so the host's \`track\` refuses it`)
}

/** A gradient's direction as `start>end`, in iOS `UnitPoint` names. */
const DEFAULT_DIRECTION = 'bottomLeading>topTrailing'
const lowerFirst = (word) => word[0].toLowerCase() + word.slice(1)
/** CSS `to top right` as `bottomLeading>topTrailing`. */
const cssDirection = (to) => {
  const words = to.replace(/^to /, '').split(' ')
  const flip = { top: 'bottom', bottom: 'top', left: 'right', right: 'left' }
  const point = (vertical, side) => {
    const horizontal = side && (side === 'left' ? 'leading' : 'trailing')
    return vertical ? vertical + (horizontal ? horizontal[0].toUpperCase() + horizontal.slice(1) : '') : horizontal
  }
  const vertical = words.find((w) => w === 'top' || w === 'bottom')
  const side = words.find((w) => w === 'left' || w === 'right')
  return `${point(vertical && flip[vertical], side && flip[side])}>${point(vertical, side)}`
}
/** `#D97757`, `0xD97757` and `0xFFD97757` all as `D97757`. */
const hexes = (list) => list.split(',').map((c) => c.trim().slice(-6).toUpperCase())
/** Each brand as `id color [stops direction]`. */
const brandRows = (text, pattern, row) => [...text.matchAll(pattern)].map((m) => {
  const { id, color, stops, direction } = row(m)
  return [id, hexes(color)[0], ...(stops ? [hexes(stops).join(','), direction] : [])].join(' ')
})
const BRAND_TABLES = {
  'apps/desktop/src/renderer/components/agent-brands.ts': (text) => brandRows(text,
    /^\s*'?([\w-]+)'?: \{ color: '(#\w+)'(?:, gradient: 'linear-gradient\((to [a-z ]+), ([^)]+)\)')? \},?$/gm,
    ([, id, color, to, stops]) => ({ id, color, stops, direction: to && cssDirection(to) })),
  'apps/ios/Kit/Sources/CodyncKit/Design/AgentBrand.swift': (text) => brandRows(text,
    /"([\w-]+)": AgentBrand\(color: (0x\w+)(?:, gradient: \[([^\]]+)\](?:, start: \.(\w+), end: \.(\w+))?)?\)/g,
    ([, id, color, stops, start, end]) => ({ id, color, stops, direction: start ? `${start}>${end}` : DEFAULT_DIRECTION })),
  'apps/android/app/src/main/kotlin/com/codync/android/AgentIcon.kt': (text) => brandRows(text,
    /"([\w-]+)" to AgentBrand\((0x\w+)(?:, listOf\(([^)]+)\)(?:, Direction\.(\w+))?)?\)/g,
    ([, id, color, stops, direction]) => ({ id, color, stops, direction: direction ? direction.split(/To(?=[A-Z])/).map(lowerFirst).join('>') : DEFAULT_DIRECTION })),
}

/** The spacing steps and the corner radii, where the page says what each is for and where the clients name them. */
const VISUAL_LANGUAGE = 'docs/design/visual-language.md'
const THEME = 'apps/desktop/src/renderer/styles/theme.css'
const section = (text, title) => text.split(/^## /m).find((part) => part.startsWith(`${title}\n`)) ?? ''
/** What the iPhone's and Android's token files name in one group, each token written as a `row` of the tables. */
const phoneTables = (group, row) => Object.fromEntries(Object.values(PHONES).map((phone) => [phone.tokens, (text) => phoneTokens(text, phone, group).flatMap(row)]))
const SPACING_TABLES = {
  [VISUAL_LANGUAGE]: (text) => [...section(text, 'Spacing').matchAll(/^\| (\d+) \|/gm)].map(([, step]) => step),
  [THEME]: (text) => [...text.matchAll(/--space-(\d+): \1px;/g)].map(([, step]) => step),
  'apps/desktop/src/renderer/lib/design-values.ts': (text) => (text.match(/type Space = 0 \| ([\d |]+)/)?.[1] ?? '').match(/\d+/g) ?? [],
  // A step is named by its value; one that isn't stands in no other table.
  ...phoneTables('Space', ({ name, value }) => (name === `Space.s${value}` ? `${value}` : `${name} ${value}`)),
}
const RADIUS_TABLES = {
  [VISUAL_LANGUAGE]: (text) => [...section(text, 'Shape').matchAll(/^\| `radius-(\w+)` \| (\d+) \|/gm)].map(([, name, px]) => `${name} ${px}`),
  [THEME]: (text) => [...text.matchAll(/--radius-(?!pill)(\w+): (\d+)px;/g)].map(([, name, px]) => `${name} ${px}`),
  // The phones' chat bubble has a corner of its own, which is no step.
  ...phoneTables('Radius', ({ name, value }) => (name === 'Radius.bubble' ? [] : `${name.replace('Radius.', '')} ${value}`)),
}

/** The rows a table has and another lacks, as `file: row`, once any of the tables changes. */
const drift = (src, readers) => {
  const files = Object.keys(readers)
  if (!src.files(files).length) return []
  const tables = files.map((file) => new Set(readers[file](src.read(file))))
  const unread = files.filter((_, i) => !tables[i].size).map((file) => `${file}: no rows read`)
  return unread.length ? unread : files.flatMap((file, i) => [...tables[i]].filter((row) => tables.some((other) => !other.has(row))).map((row) => `${file}: ${row}`))
}

/** Kotlin suppressions with no `//` reason on their own line or the line above. */
const suppressWithoutReason = (src) => {
  const findings = []
  let previous = ''
  for (const line of src.grep(SUPPRESS, ['apps/android/*.kt'], ['-B1'])) {
    if (line === '--') { previous = ''; continue }
    const match = line.match(/^(.+?)([:-])(\d+)\2(.*)$/)
    if (!match) continue
    const [, , kind, , text] = match
    if (kind === ':' && new RegExp(SUPPRESS).test(text) && !text.includes('//') && !/^\s*\/\//.test(previous)) findings.push(line)
    previous = text
  }
  return findings
}

/** The e2e code: tests and the scripts that boot and drive them. Playwright's `waitForTimeout` is ESLint's (apps/desktop). */
const E2E_PATHS = ['tools/ci-e2e-*.sh', 'tools/ci-ios-hang-samples.sh', 'tools/maestro-*.mjs', 'tools/android-emulator.mjs',
  'tools/ios-simulator.mjs', 'tools/sandbox-phones*.mjs', 'tools/phone-stand-ins.mjs', 'tools/open-simulators*.mjs', 'tools/simulator-places*.mjs', 'tools/test-phone.mjs', 'tools/until.mjs',
  'tools/agent-upstream', 'apps/maestro/*.mjs', 'apps/maestro/*.js', 'apps/desktop/e2e', 'apps/android/app/src/androidTest',
  '.github/workflows/*e2e*.yml']
const FIXED_SLEEP = String.raw`(^|[^A-Za-z0-9_.])(sleep [0-9$"(]|sleep\(|setTimeout\()|\.sleep\(|SystemClock\.sleep|Thread\.sleep|(^|[^A-Za-z0-9_.])delay\(|usleep|Task\.sleep`
/** The lines in `paths` matching `pattern` with no `<excuse>` reason on them or on the line above. */
const unexcused = (src, pattern, paths, excuse) => {
  const findings = []
  const matches = new RegExp(pattern)
  let previous = ''
  for (const line of src.grep(pattern, paths, ['-B1'])) {
    if (line === '--') { previous = ''; continue }
    const match = line.match(/^(.+?)([:-])(\d+)\2(.*)$/)
    if (!match) continue
    const [, , kind, , text] = match
    if (kind === ':' && matches.test(text) && !text.includes(excuse) && !previous.includes(excuse)) findings.push(line)
    previous = text
  }
  return findings
}
/** A sleep line in the e2e code with no `sleep-ok:` reason. */
const fixedSleep = (src) => unexcused(src, FIXED_SLEEP, E2E_PATHS, 'sleep-ok:')

/** What sends a key with a call, or reads this computer's own, outside the one place that does; tests aside. */
const LOCAL_KEY = [
  { pattern: String.raw`\.bearer_auth\(|\.header\("[Aa]uthorization"|read(_to_string)?\(.*join\("token"\)`,
    paths: ['host/src/*.rs', ':(exclude)host/src/local_api/key.rs', ':(exclude)host/src/*tests.rs'] },
]

/**
 * The calls that have the system write a date, a time, a number or a size, by client. Left to itself it uses the
 * computer's or the phone's language, so each names a locale on its line, unless what it writes reads the `same` everywhere.
 * A `never` one misses a setting of the device's even so.
 */
const SYSTEM_FORMATS = [
  { paths: ['apps/*.swift', ':(exclude)*Tests/*'], same: /\.time\(pattern:|\.iso8601/,
    calls: String.raw`\.formatted\(|(ByteCount|Date|Number|DateComponents|DateInterval|RelativeDateTime|Measurement|List|PersonNameComponents)Formatter\(` },
  // `java.time` doesn't know whether the phone is set to 12 or 24 hours; `java.text` does.
  { paths: ['apps/android/*.kt', ':(exclude)*/src/test/*', ':(exclude)*/src/androidTest/*'], never: /\.ofLocalized(Date)?Time\(/,
    calls: String.raw`DateTimeFormatter\.of|DateFormat\.get|SimpleDateFormat\(|DateFormatSymbols(\(|\.get)|DateUtils\.|(Measure|Number|DecimalFormatSymbols|CompactDecimal)Format\.get|RelativeDateTimeFormatter\.get|format(Short)?FileSize` },
  { paths: ['apps/desktop/src/*.ts', 'apps/desktop/src/*.tsx', ':(exclude)*.test.ts'], same: /resolvedOptions\(/,
    calls: String.raw`\.toLocale(Date|Time)?String\(|Intl\.(DateTimeFormat|NumberFormat|RelativeTimeFormat|DurationFormat|ListFormat)\(` },
  // chrono's names of days and months, and its forms by locale; its digits read the same everywhere.
  { paths: ['host/src/tui/*.rs'], calls: String.raw`\.format\("[^"]*%[-_0^#]?[aAbBhcxXrpP]` },
]
/** A name for a locale: a literal one (`Locale.US`, `'en-US'`) is another language than the app's too. */
const A_LOCALE = /\b(locale|[a-z]\w*Locale)\b/
const systemFormats = (src) => SYSTEM_FORMATS.flatMap(({ paths, calls, same, never }) => unexcused(src, calls, paths, 'app-format-ok:').filter((line) => {
  const text = line.replace(/^.+?:\d+:/, '')
  return never?.test(text) || (!A_LOCALE.test(text) && !same?.test(text))
}))

/** Where agents are told how to wait: the workflows, the skills and the guides. */
const WAIT_RULE_PATHS = ['.claude/workflows', '.agents/skills', 'docs/guides']
/** Ways of waiting for CI that wake the model for nothing: watching commands, a long sleep, the gate's old `--wait`. */
const CI_POLL = String.raw`gh pr checks[^|;&]*--watch|gh run watch|gh event listen|(^|[^A-Za-z0-9_.])sleep +([3-9][0-9]|[0-9]{3,})|pr-gate\.py[^|;&]*--wait|--wait [0-9]`
/** A foreground `timeout` of more than 240 s, also one a workflow script fills in (`timeout ${seconds}`). */
const LONG_WAIT = String.raw`(^|[^A-Za-z0-9_.-])timeout +(24[1-9]|2[5-9][0-9]|[3-9][0-9]{2}|[0-9]{4,}|[$][{])`
/** A CI-polling line in the agents' instructions with no `watch-ok:` reason. */
const ciPolling = (src) => unexcused(src, CI_POLL, WAIT_RULE_PATHS, 'watch-ok:')

/** The lines under the flow command that starts on line `i`, whose name stands at `column`. */
const under = (lines, i, column) => {
  const end = lines.findIndex((line, j) => j > i && line.trim() && line.length - line.trimStart().length <= column)
  return lines.slice(i + 1, end < 0 ? undefined : end)
}

/** An `extendedWaitUntil` that waits for something to show (`visible:`) for less than `MAESTRO_MIN_WAIT_MS` after the
 * waits right before it, not `optional`, with no `wait-ok:` reason in its block or on the line above. */
const maestroShortWaits = (src) => src.list(['apps/maestro/**/*.yaml']).flatMap((file) => {
  const lines = src.read(file).split('\n')
  // How long the waits since the last action may have taken.
  let waited = 0
  return lines.flatMap((line, i) => {
    const command = line.match(/^\s*-\s+(\w+)/)?.[1]
    if (command && !MAESTRO_LOOKS.includes(command)) waited = 0
    const start = line.match(/^(\s*)(-\s+)?extendedWaitUntil:\s*(#.*)?$/)
    if (!start) return []
    const block = under(lines, i, start[1].length + (start[2]?.length ?? 0))
    const timeout = Number(block.map((b) => b.match(/^\s*timeout:\s*(\d+)/)).find(Boolean)?.[1])
    const own = timeout - waited
    waited = Math.max(waited, timeout || 0)
    const shows = block.some((b) => /^\s*visible:/.test(b))
    const excused = block.some((b) => /^\s*optional:\s*true/.test(b) || b.includes('wait-ok:')) || [line, lines[i - 1] ?? ''].some((l) => l.includes('wait-ok:'))
    return own < MAESTRO_MIN_WAIT_MS && shows && !excused ? [`${file}:${i + 1}:timeout ${timeout}${own < timeout ? `, ${Math.max(own, 0)} of its own` : ''}`] : []
  })
})

/** A command like `wrong` as the first thing after the app was started, with no wait before it. */
const maestroFirstAfterStart = (src, wrong) => src.list(['apps/maestro/**/*.yaml']).flatMap((file) => {
  let started = false
  return src.read(file).split('\n').flatMap((line, i) => {
    // Another subflow looks at the screen itself; a `runFlow` with its own commands, or a script, doesn't.
    const subflow = line.match(/^\s*(?:-\s+runFlow|file):\s*(\S+)\.yaml/)?.[1]
    // start-app.yaml starts the app and waits for nothing.
    if (subflow) started = /\bstart-app$/.test(subflow)
    const command = line.match(/^\s*-\s+(\w+)/)?.[1]
    if (command === 'launchApp') started = true
    if (!started || !command || ['launchApp', 'runFlow', 'runScript', 'evalScript'].includes(command)) return []
    started = false
    return wrong.test(line) ? [`${file}:${i + 1}:${line.trim()}`] : []
  })
})

/** The lines of a start that does no more than start-app.yaml: `launchApp` stops the app first by itself. */
const MAESTRO_PLAIN_START = /^\s*(#.*|appId:.*|stopApp: true|arguments:|"-reviewInvitationOff": true)?$/

/** A start of the app that gives it nothing of its own, outside the shared step for that. The two phones' starts stand
 * one after the other, and either may be the one with the arguments. */
const maestroOwnStart = (src) => src.list(['apps/maestro/**/*.yaml']).filter((file) => !file.endsWith('/start-app.yaml')).flatMap((file) => {
  const lines = src.read(file).split('\n')
  const starts = lines.flatMap((line, i) => {
    const start = line.match(/^(\s*-\s+)launchApp\b/)
    return start ? [{ i, plain: under(lines, i, start[1].length).every((l) => MAESTRO_PLAIN_START.test(l)) }] : []
  })
  return starts.filter((_, k) => starts.slice(Math.max(k - 1, 0), k + 2).every(({ plain }) => plain))
    .map(({ i }) => `${file}:${i + 1}:${lines[i].trim()}`)
})

/** A start of the iPhone app that lets the rating window come up, in a flow that sends from the message box. */
const maestroRatingWindow = (src) => src.list(['apps/maestro/**/*.yaml']).flatMap((file) => {
  const lines = src.read(file).split('\n')
  if (!lines.some((line) => /^\s*(-\s+tapOn|text):\s*["']?Send["']?\s*(#.*)?$/.test(line))) return []
  return lines.flatMap((line, i) => {
    const start = line.match(/^(\s*-\s+)launchApp\b/)
    if (!start) return []
    const command = [line, ...under(lines, i, start[1].length)]
    return command.some((l) => /"-reviewInvitation|\.android\./.test(l)) ? [] : [`${file}:${i + 1}:${line.trim()}`]
  })
})

/** A centered scroll down in a bot's details, from the tap that opens them until they are closed or the flow goes back
 * to the bots. */
const maestroCenteredRows = (src) => src.list(['apps/maestro/**/*.yaml']).flatMap((file) => {
  const lines = src.read(file).split('\n')
  let inDetails = false
  return lines.flatMap((line, i) => {
    if (/^\s*(-\s+tapOn|text):.*, view details/.test(line)) inDetails = true
    else if (/^\s*(-\s+tapOn|text):.*Close details|^\s*(-\s+runFlow|file):.*(bot-list|start-app)\.yaml|^\s*-\s+launchApp\b/.test(line)) inDetails = false
    const start = line.match(/^(\s*-\s+)scrollUntilVisible:/)
    if (!inDetails || !start) return []
    const block = under(lines, i, start[1].length)
    const centered = block.some((b) => /^\s*centerElement:\s*true\b/.test(b)) && !block.some((b) => /^\s*direction:\s*["']?UP\b/.test(b))
    return centered ? [`${file}:${i + 1}:${(block.find((b) => /^\s*element:/.test(b)) ?? line).trim()}`] : []
  })
})

/** A tag of random letters in a script of a flow that types what its scripts make: its own, or the setup its header names. */
const maestroTypedLetters = (src) => {
  // A commit may change only the flow, a script of it or a shared step.
  if (!src.list(['apps/maestro/**']).length) return []
  const scripts = new Set(src.tree(['apps/maestro/**/*.js', 'apps/maestro/**/*.mjs']))
  const flows = src.readAll(src.tree(['apps/maestro/**/*.yaml']))
  // What a shared step types comes from the flow: `inputText: ${TEXT}` in the step, `TEXT: ${output.tag}` in the flow.
  const given = flows.flatMap(({ text }) => [...text.matchAll(/^\s*-\s+inputText:.*\$\{([A-Z_]+)\}/gm)].map(([, name]) => name))
  const typed = new RegExp(`^\\s*(${['-\\s+inputText', ...new Set(given)].join('|')}):.*\\$\\{`, 'm')
  return flows.filter(({ text }) => typed.test(text)).flatMap(({ file, text }) => {
    const setup = text.match(/^# maestro-run: setup (\S+)/m)?.[1]
    return [file.replace(/\.yaml$/, '.js'), `${dirname(file)}/${setup}`].filter((script) => scripts.has(script)).flatMap((script) =>
      src.read(script).split('\n').flatMap((line, i) => (line.includes('.toString(36)') ? [`${script}:${i + 1}:${line.trim()}`] : [])))
  })
}

/** The tool tests and fixtures: the ones that build scratch repositories. */
const TOOL_TESTS = ['tools/**/*-test.mjs', 'tools/**/*-test.py', 'tools/**/*-fixture.mjs']
const GIT_CALL = /(?:execFileSync|spawnSync|spawn|execFile)\(\s*['"]git['"]|\[\s*['"]git['"]/
// The file deletes the GIT_* variables from its own environment (a filter that builds a copy clears nothing by itself).
const CLEARS_GIT = /\bdelete process\.env\[|\bdel os\.environ\[|\bos\.environ\.pop\(/
// An env that is the caller's own: `process.env`, a spread of it, or `os.environ`.
const CALLER_ENV = /\benv\s*[:=]\s*(\{\s*\.\.\.process\.env\b|process\.env\b|(dict\()?os\.environ\b)/
const IDENTITY_WRITE = /['"]config['"],\s*['"]user\.|git config (--\S+ )?user\./
/** A git call with the caller's GIT_* variables (none cleared in the file, and no env of its own or the caller's), or a
 * `config user.*` write. */
const toolTestGit = (src) => src.list(TOOL_TESTS).flatMap((file) => {
  const lines = src.read(file).split('\n')
  const clears = lines.some((line) => CLEARS_GIT.test(line))
  return lines.flatMap((line, i) => {
    const call = lines.slice(i, i + 3).join(' ')
    const inherits = !clears && GIT_CALL.test(line) && (!/\benv\s*[:=]/.test(call) || CALLER_ENV.test(call))
    return inherits || IDENTITY_WRITE.test(line) ? [`${file}:${i + 1}:${line.trim()}`] : []
  })
})

const tooLong = (src, files, limit) => src.files(files).flatMap((file) => {
  const lines = src.read(file).split('\n').length - 1
  return lines > limit ? [`${file}: ${lines} lines (limit ${limit})`] : []
})

/** The root AGENTS.md's most bytes: about 5,000 tokens, which every session pays for. */
const ROOT_AGENT_FILE_MAX = 12_800
/** The most bytes Codex reads of the AGENTS.md files from the root down to a folder (`project_doc_max_bytes`). */
const AGENT_FILES_MAX = 32 * 1024

const agentFileSizes = (src) =>
  src.list(['AGENTS.md', '**/AGENTS.md']).flatMap((file) => {
    const folders = dirname(file).split('/').filter((part) => part !== '.')
    const chain = folders.map((_, i) => `${folders.slice(0, i + 1).join('/')}/AGENTS.md`)
    const files = [...new Set(['AGENTS.md', ...chain])].filter((path) => src.exists(path))
    const bytes = files.reduce((sum, path) => sum + src.size(path), 0)
    const limit = file === 'AGENTS.md' ? ROOT_AGENT_FILE_MAX : AGENT_FILES_MAX
    return bytes > limit ? [`${files.join(' + ')}: ${bytes} bytes (limit ${limit})`] : []
  })

const skillCopies = (src) => {
  const files = src.list(['.claude/skills/*/**', '.agents/skills/*/**'])
  if (!files.length) return []
  // The names of the skills that are folders in `root`; a link to the other agent's folder is a file to git.
  const skillsIn = (root) => [...new Set(files.filter((file) => file.startsWith(root)).map((file) => file.split('/')[2]))]
  const lines = src.exists('.gitignore') ? src.read('.gitignore').split(/\r?\n/) : []
  const ignored = (name) => lines.includes(`/.agents/skills/${name}/`)
  return [
    // A skill of ours is one git tracks: on the disk the app's copy of a new skill is there as well.
    ...skillsIn('.claude/skills/').filter((name) => !ignored(name) && !src.tracked(`.agents/skills/${name}/SKILL.md`))
      .map((name) => `.gitignore: /.agents/skills/${name}/ is missing`),
    ...skillsIn('.agents/skills/').filter(ignored).map((name) => `.gitignore: /.agents/skills/${name}/ is a skill of ours`),
  ]
}

/** What the checks read: the working tree, or with `staged` the index and only the files the commit changes. `base` is
 * the commit the change starts from, for the checks that compare with it, `description` its pull request's and `branch` the
 * branch that comes from. */
const source = (cwd, staged, base, description, branch) => {
  const git = (args, { emptyOnNoMatch = false, env } = {}) => {
    try {
      return execFileSync('git', args, { cwd, encoding: 'utf8', maxBuffer: 64 << 20, env: env && { ...process.env, ...env } })
    } catch (error) {
      // git grep exits 1 when nothing matches.
      if (emptyOnNoMatch && error.status === 1) return ''
      throw error
    }
  }
  const lines = (text) => text.split('\n').filter(Boolean)
  const texts = new Map()
  /** Whether `file` is in the working tree, a dangling symlink included. */
  const present = (file) => {
    try {
      lstatSync(join(cwd, file))
      return true
    } catch {
      return false
    }
  }
  const tracked = (file) => git(['ls-files', '--', file]).trim() !== ''
  const merging = staged && git(['rev-parse', '-q', '--verify', 'MERGE_HEAD'], { emptyOnNoMatch: true }) !== ''
  /** The files matching `paths` the commit changes; in a merge only those that differ from both sides. */
  const changed = (paths) => {
    // NUL-separated: a line-per-file list quotes names with spaces or non-ASCII, which then match no path.
    const names = (args) => git(['diff', '--cached', '--name-only', '-z', ...args, '--', ...paths]).split('\0').filter(Boolean)
    const ours = names(['--diff-filter=d'])
    if (!merging) return ours
    const theirs = new Set(names(['MERGE_HEAD']))
    return ours.filter((file) => theirs.has(file))
  }
  const atBase = (file) => (git(['ls-tree', '--name-only', base, '--', file]).trim() ? git(['show', `${base}:${file}`]) : undefined)
  let pathsAtBase
  /** Each file that differs from `base`, a new one included, with the path it had there. */
  const differing = () => {
    if (pathsAtBase) return pathsAtBase
    pathsAtBase = new Map()
    const fields = git(['diff', '--name-status', '-M', '-z', ...(staged ? ['--cached'] : []), base]).split('\0')
    for (let i = 0; i + 1 < fields.length; i += 2) {
      const from = fields[i + 1]
      if (/^R/.test(fields[i])) i += 1
      pathsAtBase.set(fields[i + 1], from)
    }
    if (!staged) for (const file of git(['ls-files', '--others', '--exclude-standard', '-z']).split('\0').filter(Boolean)) pathsAtBase.set(file, file)
    return pathsAtBase
  }
  const globs = (paths) => paths.map((path) => `:(glob)${path}`)
  const tree = (paths) => git(['ls-files', '-z', '--cached', ...(staged ? [] : ['--others', '--exclude-standard']), '--', ...globs(paths)])
    .split('\0').filter((file) => file && (staged || present(file)))
  return {
    /** The files of `paths` to check (paths without glob characters): all, or the changed ones when staged. */
    files: (paths) => (staged ? changed(paths) : paths),
    /** Tracked and new files matching the glob `paths`, or the staged changed ones. */
    list: (paths) => (staged ? changed(globs(paths)) : tree(paths)),
    /** Every file matching the glob `paths`, changed or not. */
    tree,
    /** The text of the pull request's description, in CI. */
    description,
    /** The branch of the pull request, in CI. */
    branch,
    /** What the change is compared with: the files that differ (deleted ones too), the path a file had at `base` before it
     * moved, whether it differs now, its text there when it does, and any text there; `undefined` for one it lacks.
     * `lines`: each changed file with how many of its lines did; `date`: the day it was committed. */
    base: base && {
      paths: () => [...differing().keys()],
      pathOf: (file) => differing().get(file) ?? file,
      changed: (file) => differing().has(file),
      before: (file) => (differing().has(file) ? atBase(differing().get(file)) : undefined),
      read: (file) => atBase(file),
      lines: () => changedFiles(cwd, base),
      date: () => git(['show', '-s', '--format=%cs', base]).trim(),
    },
    /**
     * `git grep -n -E` output lines; tracked and new files, or the staged changed files from the index. The locale is
     * the pattern's, never the shell's, which has none under launchd: there `[’']` would match half a character. A `-P`
     * pattern runs in the C locale: under a UTF-8 one git turns on PCRE's UTF mode, where `\xE2` is the character U+00E2,
     * not a byte.
     */
    grep(pattern, paths, extra = [], syntax = '-E') {
      const options = { emptyOnNoMatch: true, env: { LC_ALL: syntax === '-P' ? 'C' : 'C.UTF-8' } }
      if (!staged) return lines(git(['grep', '--untracked', '-n', ...extra, syntax, pattern, '--', ...paths], options))
      const files = changed(paths)
      if (!files.length) return []
      return lines(git(['--literal-pathspecs', 'grep', '--cached', '-n', ...extra, syntax, pattern, '--', ...files], options))
    },
    /** Whether `file` is in the working tree, or in the index when staged. */
    exists: (file) => (staged ? tracked(file) : existsSync(join(cwd, file))),
    /** Whether `file` is in the index, whatever is on the disk. */
    tracked,
    /** A file's text, from the index when staged. */
    read(file) {
      // Several rules read the same flow, and each read of the index starts a git.
      if (!texts.has(file)) texts.set(file, staged ? git(['show', `:${file}`]) : readFileSync(join(cwd, file), 'utf8'))
      return texts.get(file)
    },
    /** Many files as `[{ file, text }]`, for a rule that reads a whole app: one git for all of them when staged. */
    readAll(files) {
      const left = staged ? files.filter((file) => !texts.has(file)) : []
      let out = left.length && execFileSync('git', ['cat-file', '--batch'], { cwd, input: left.map((file) => `:${file}\n`).join(''), maxBuffer: 256 << 20 })
      for (const file of left) {
        // `<object> blob <size>`, the text and a line break.
        const from = out.indexOf('\n') + 1
        const to = from + Number(out.toString('latin1', 0, from).split(' ')[2])
        texts.set(file, out.toString('utf8', from, to))
        out = out.subarray(to + 1)
      }
      return files.map((file) => ({ file, text: this.read(file) }))
    },
    /** A file's size in bytes, from the index when staged. */
    size: (file) => (staged ? Number(git(['cat-file', '-s', `:${file}`])) : lstatSync(join(cwd, file)).size),
    /** The staged diff of `paths`, without context. */
    stagedDiff: (paths) => git(['diff', '--cached', '-U0', '--', ...paths]).split('\n'),
  }
}

/** Every finding as `[check, lines]`, for the checks that apply (`only`: the one of that name). */
export const lint = (cwd, { staged = false, base, only, description, branch } = {}) => {
  const src = source(cwd, staged, base, description, branch)
  return CHECKS.filter((check) => (staged ? !check.described : !check.staged) && (!only || check.name === only)).flatMap((check) => {
    const found = check.run ? check.run(src) : src.grep(check.pattern, check.paths)
    return found.length ? [[check, found]] : []
  })
}

/**
 * The commit a change into `dev`, or into the part before it in a chain, starts from. In CI the first parent of the pull
 * request's merge commit; here where the branch left `origin/dev`, and in a merge of `dev` the commit merged in. None for
 * a release into `main`, a push, or a clone without `origin/dev` or too shallow to hold where the two met: nothing to
 * compare with there.
 */
export const changeBase = (cwd, { staged = false, env = process.env } = {}) => {
  const git = (...args) => execFileSync('git', args, { cwd, encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] }).trim()
  if (env.GITHUB_ACTIONS) return env.GITHUB_BASE_REF && env.GITHUB_BASE_REF !== 'main' ? git('rev-parse', '--verify', 'HEAD^1') : undefined
  const found = (...args) => {
    try {
      return git(...args)
    } catch (error) {
      if (error.status === 1) return undefined // No such ref, or no common commit.
      throw error
    }
  }
  const known = (ref) => found('rev-parse', '-q', '--verify', ref)
  if (!known('origin/dev') || !known('HEAD')) return undefined
  const merged = staged && known('MERGE_HEAD')
  const base = found('merge-base', merged || 'HEAD', 'origin/dev')
  return merged && base !== merged ? undefined : base
}

/** Whether a finding of `check` fails the run: one the pull request's description can answer is only said in advance here. */
export const holds = (check, env = process.env) => !check.described || Boolean(env.GITHUB_ACTIONS)

const main = () => {
  const staged = process.argv.includes('--staged')
  const cwd = execFileSync('git', ['rev-parse', '--show-toplevel'], { encoding: 'utf8' }).trim()
  const base = changeBase(cwd, { staged })
  const findings = lint(cwd, { staged, base, description: process.env.PR_BODY, branch: process.env.GITHUB_HEAD_REF })
  const note = staged && base && sizeNote(changedFiles(cwd, base))
  if (note) console.error(note)
  for (const [check, found] of findings) {
    console.error(`${check.name}${holds(check) ? '' : ' (its pull request will be asked)'}: ${check.message}`)
    for (const line of found) console.error(`  ${line}`)
  }
  if (findings.some(([check]) => holds(check))) process.exit(1)
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main()
