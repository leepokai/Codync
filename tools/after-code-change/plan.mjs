#!/usr/bin/env node
// Picks the after-code-change tier and the e2e tests a change needs, from its diff alone: no agent judgement.
// Rules: docs/guides/after-code-change.md. Usage:
//   node tools/after-code-change/plan.mjs [--base origin/dev] [--tier light|standard|full] [--at-least <tier>] [--dir <worktree>]
//   --commit <sha> replays a past commit: its own diff, and the history before it.
import { execFileSync } from 'node:child_process'
import { existsSync, readdirSync, readFileSync, realpathSync } from 'node:fs'
import { basename, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { desktopProblem } from '../desktop-here.mjs'
import { readFlow } from '../maestro-flows.mjs'

export const TIERS = ['light', 'standard', 'full']
// How many subagents the reviewer may start, at most.
const SUBAGENTS = { light: 0, standard: 2, full: 4 }
// A light code change: at most this many changed lines over at most this many files, in one area.
export const LIGHT_LINES = 40
export const LIGHT_FILES = 3
// The most changed lines of code (added + deleted) one pull request holds: docs/guides/after-code-change/splitting.md.
export const SIZE_LIMIT = 1500

// A file of unit tests, by its path alone.
const UNIT_TESTS = /(\.test\.[cm]?[jt]sx?$|(^|\/|_)tests?\.rs$|\/src\/(.+\/)?tests\/[^/]+\.rs$|^host\/(crates\/[^/]+\/)?tests\/|Tests?\/[^/]+\.swift$|\/src\/(test|androidTest)\/)/

// What a path is, first match wins. `full` names why it needs the full tier.
// `specs: 'all'` reaches every view (the whole Playwright suite in the full tier, else the specs that name the path),
// `'match'` the specs whose names match the path, `'none'` none.
// `inert` paths never count toward the tier; paths with neither specs nor phones count toward it but walk no app.
// `tags` names Maestro tags a path's words can't (`screen` is a stop word).
export const RULES = [
  // Paths that never run in an app: their own checks (site build, CI) are enough. Markdown compiled into a program is code.
  { area: 'docs', test: /^(?!host\/(src|crates)\/|apps\/[^/]+\/src\/)(docs\/.*|.*\.md|LICENSE.*)$/, inert: true },
  { area: 'ci', test: /^\.github\//, inert: true },
  { area: 'agent-config', test: /^(\.claude|\.agents|\.githooks)\//, inert: true },
  { area: 'web', test: /^web\//, inert: true },
  // Programs of their own: no app to walk, but a large change still counts as standard.
  { area: 'tools', test: /^tools\// },
  { area: 'workers', test: /^(relay|private-relay|discord)\// },
  { area: 'marketing', test: /^marketing\// },
  // Lint settings: the lint run is their check.
  { area: 'lint', test: /((eslint|stylelint)\.config\.[cm]?js|\.swiftlint\.yml|detekt[^/]*\.yml|clippy\.toml)$/, inert: true },
  // The full tier: packaging, the desktop main process, platform code and the wire every client speaks.
  { area: 'packaging', test: /^(packaging\/|apps\/project\.yml|apps\/desktop\/(electron-builder[^/]*|package(-lock)?\.json|native\/|resources\/))/, full: 'packaging', specs: 'all' },
  { area: 'desktop-main', test: /^apps\/desktop\/src\/(main|preload)\//, full: 'desktop main process', specs: 'all' },
  { area: 'platform', test: /^(host\/src\/service\/|host\/crates\/agent\/src\/shell\.rs|apps\/screen-(macos|linux)|host\/(src\/screen|crates\/(computer|screen-protocol))\/)/, full: 'platform code', specs: 'all' },
  // Apple's speech recognition, for the iPhone app and the Mac's speech helper.
  { area: 'platform', test: /^apps\/speech-apple\//, full: 'platform code', specs: 'match', phones: 'match', tags: ['dictation', 'call'] },
  {
    area: 'wire',
    test: /^(host\/src\/(compat\.rs|api\/events\.rs|api\/mod\.rs|hub\/sync\.rs|remote\/(channel|relay|crypto|identity|push))|apps\/desktop\/src\/(shared\/ipc\.ts|renderer\/client\/)|apps\/ios\/Kit\/Sources\/CodyncKit\/Client\/|apps\/android\/core\/src\/main\/.*\/(HostClient|ChannelSocket|EncryptedChannel|Handshake|Frames|Compatibility|RelayCrypto|XWing)\.kt$)/,
    full: 'protocol / wire',
    specs: 'all',
  },
  // The standard tier. Unit tests run with the code they test; they pick no app test of their own.
  { area: 'unit-tests', test: UNIT_TESTS },
  { area: 'desktop-e2e', test: /^apps\/desktop\/e2e\/[^/]+\.spec\.ts$/, specs: 'self' },
  // The remote screen viewer, the layer it opens in (FadeLayer) and the stand-in screen helper its flow runs on.
  {
    area: 'phones',
    test: /^apps\/(ios\/Kit\/Sources\/CodyncUI\/(Screen\/|Chrome\.swift$)|android\/app\/src\/main\/kotlin\/com\/codync\/android\/Screen[A-Z][^/]*\.kt$|desktop\/e2e\/screen-helper-stand-in\.mjs$)/,
    specs: 'none',
    phones: 'match',
    tags: ['remote-screen'],
  },
  { area: 'desktop-e2e', test: /^apps\/desktop\/e2e\/(sandbox|phone|overlay)\.tsx?$|^apps\/desktop\/e2e\/playwright/, specs: 'all' },
  { area: 'desktop-e2e', test: /^apps\/desktop\/e2e\//, specs: 'match' },
  { area: 'desktop', test: /^apps\/desktop\/src\/renderer\/demo\//, specs: 'none' },
  { area: 'desktop', test: /^apps\/desktop\/src\/(renderer\/views|shared)\//, specs: 'match' },
  { area: 'desktop', test: /^apps\/desktop\//, specs: 'all' },
  { area: 'tui', test: /^host\/src\/tui\//, specs: 'none' },
  // Host paths every chat goes through: their own names pick no meaningful spec.
  { area: 'host', test: /^host\/(Cargo\.(toml|lock)|crates\/agent\/|src\/(main\.rs|hub\.rs|hub\/|store\/|agent\/(mod\.rs|bot\/)))/, specs: 'all', phones: 'smoke' },
  { area: 'host', test: /^host\//, specs: 'match', phones: 'match' },
  { area: 'cloud', test: /^cloud\//, specs: 'match', phones: 'match' },
  { area: 'phones', test: /^apps\/maestro\/[^/]+\.ya?ml$/, specs: 'none', phones: 'self' },
  { area: 'phones', test: /^apps\/(ios|android|maestro|shared)\//, specs: 'none', phones: 'match' },
]
// Files a tool writes or a translator fills: nobody reads their diff line by line.
const GENERATED = /(^|\/)(package-lock\.json|Cargo\.lock|Package\.resolved|gradle\.lockfile|bun\.lock|project\.pbxproj)$|\/Languages\/|\/values[^/]*\/strings[^/]*\.xml$|^web\/public\/demo\/|(^|\/)fixtures\/|\.svg$/i
// What the `docs` rule and UNIT_TESTS leave out: the user manual, the e2e suites, the Maestro flows, the tools' self-checks,
// and the helpers and data in a folder of tests.
const DOCS_AND_TESTS = /\.mdx$|^apps\/desktop\/e2e\/|^apps\/maestro\/|[-_]test\.(mjs|py)$|(^|\/)([^/]+-)?(tests?|Tests|testFixtures|test-support)\//
const OTHER = { area: 'other', specs: 'all', phones: 'smoke' }

// Words in a path that name no feature.
const STOP = new Set(`src renderer view views component components store lib main index app apps host crate crates test tests
  spec ts tsx js mjs rs swift kt kts yaml yml json css desktop ios android kit codync codyncui codynckit ui core java kotlin
  pokai com dev sources source mod util utils helper helpers type types model models screen screens shared e2e api
  the and of to on in a an new`.split(/\s+/))

// Words too common in paths to tie one to a test: a path picked by these alone counts as unmapped.
const GENERIC = new Set(['bot', 'agent', 'chat', 'work', 'host'])

const singular = (w) => (w.length > 3 && w.endsWith('s') && !w.endsWith('ss') ? w.slice(0, -1) : w)
/** The feature words of a path or file name: `views/chat/ConnectorDetail.tsx` → connector, detail, chat. */
export const words = (path) =>
  path
    .replace(/\.[a-z]+$/i, '')
    .replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .split(/[^A-Za-z0-9]+/)
    .map((w) => singular(w.toLowerCase()))
    .filter((w) => w.length > 1 && !STOP.has(w))

/** The words of a path that can tie it to a test. */
const featureWords = (path) => new Set(words(path).filter((w) => !GENERIC.has(w)))

/** A test named `a-b-c` matches when its first word or two of its words are among the changed words. */
const matches = (name, changed) => {
  const own = words(name)
  if (!own.length) return false
  const hits = own.filter((w) => changed.has(w)).length
  return changed.has(own[0]) || hits >= Math.min(2, own.length)
}

const SPEC = /^apps\/desktop\/e2e\/([^/]+\.spec\.ts)$/
const FLOW = /^apps\/maestro\/([^/]+\.ya?ml)$/
export const ANDROID_TESTS = 'apps/android/app/src/androidTest'
const INSTRUMENTED = /^apps\/android\/app\/src\/androidTest\/(?:.+\/)?([^/]+Test)\.kt$/
// What the Android app is built from or talks to: its own code, the flows, the texts and pictures it shares with the
// iPhone, and the host.
const REACHES_ANDROID = /^(apps\/(android|maestro|shared)\/|apps\/ios\/.*\/(Languages|Announcements|ArtifactPage)\/|host\/)/
// Commits larger than this say little about which test goes with which file.
export const HISTORY_FILES = 30

/** Tests (by `pattern`'s file name) changed in an earlier commit together with `path`. */
const coChanged = (history, path, pattern) =>
  history.filter((files) => files.includes(path)).flatMap((files) => files.map((f) => f.match(pattern)?.[1]).filter(Boolean))

export const classify = (path) => {
  const rule = RULES.find((r) => r.test.test(path)) ?? OTHER
  return { specs: 'none', phones: 'none', ...rule, test: undefined }
}

/**
 * How much code a change makes a reviewer read, against SIZE_LIMIT. Tests and docs don't count, so leaving them out never
 * makes a change fit; nor do generated files, translations and a version bump.
 */
export const sizeOf = (files) => {
  // By path, not by area: the first rule that matches a test file is often its folder's (`workers`, `wire`), not `unit-tests`.
  const unread = (path) => [GENERATED, DOCS_AND_TESTS, UNIT_TESTS].some((r) => r.test(path)) || classify(path).area === 'docs'
  const code = files.filter((f) => !f.versionOnly && !unread(f.path))
  const lines = code.reduce((n, f) => n + f.lines, 0)
  const largest = code.toSorted((a, b) => b.lines - a.lines).slice(0, 5).map((f) => `${f.path} (${f.lines})`)
  return { lines, limit: SIZE_LIMIT, over: lines > SIZE_LIMIT, largest }
}

/** The tier from what changed, raised or forced by the caller. `asked` is the tier the caller forced or raised to. */
const pickTier = (runtime, changed, { force, atLeast }) => {
  const reasons = []
  const areas = [...new Set(runtime.filter((k) => k.area !== 'unit-tests').map((k) => k.area))]
  const lines = runtime.reduce((n, k) => n + k.lines, 0)
  const fullBy = [...new Set(runtime.filter((k) => k.full).map((k) => k.full))]
  let tier
  if (fullBy.length) {
    tier = 'full'
    reasons.push(`full: ${fullBy.join(', ')} (${runtime.filter((k) => k.full).map((k) => k.path).slice(0, 5).join(', ')})`)
  } else if (!runtime.length) {
    tier = 'light'
    reasons.push(changed.length ? 'light: only docs, CI, agent config or the site changed' : 'light: nothing but a version bump changed')
  } else if (areas.length <= 1 && runtime.length <= LIGHT_FILES && lines <= LIGHT_LINES) {
    tier = 'light'
    reasons.push(`light: ${lines} changed lines in ${runtime.length} file(s), one area (${areas[0] ?? 'unit tests'})`)
  } else {
    tier = 'standard'
    reasons.push(`standard: ${lines} changed lines in ${runtime.length} file(s), areas ${areas.join(', ')}`)
  }
  const raised = atLeast && TIERS.indexOf(atLeast) > TIERS.indexOf(tier) ? atLeast : null
  const asked = force ?? (atLeast && TIERS.indexOf(atLeast) >= TIERS.indexOf(tier) ? atLeast : null)
  const wanted = force ?? raised
  if (wanted && wanted !== tier) {
    reasons.push(`forced to ${wanted} (the plan picked ${tier})`)
    tier = wanted
  }
  return { tier, asked, reasons, areas, lines }
}

/**
 * Desktop specs: the ones a path's own words name, and the ones edited in the same small commits as it before.
 * Only the full tier runs the whole suite here; the rest of it is CI's. A picked list always has the smoke spec.
 */
const pickSpecs = (runtime, tier, specs, history) => {
  const named = new Set()
  const unmapped = []
  const whole = tier === 'full'
  for (const k of runtime) {
    if (k.specs === 'none') continue
    if (k.specs === 'self') {
      named.add(k.path.split('/').pop())
      continue
    }
    const own = featureWords(k.path)
    const hit = new Set([...specs.filter((s) => matches(s.replace(/\.spec\.ts$/, ''), own)), ...coChanged(history, k.path, SPEC)])
    if (hit.size) hit.forEach((s) => named.add(s))
    else unmapped.push(k.path)
  }
  if (runtime.some((k) => k.specs !== 'none')) named.add('smoke.spec.ts')
  return { whole, specs: whole ? [] : [...named].filter((s) => specs.includes(s)).sort(), unmapped }
}

/** Maestro tags: smoke plus the areas the change names, as docs/guides/test-stack/e2e-checks.md#e2e-checks-by-tool says. */
const pickTags = (runtime, tier, flows, history) => {
  const tags = new Set()
  const phoneKinds = runtime.filter((k) => k.phones !== 'none')
  for (const k of phoneKinds) {
    k.tags?.forEach((t) => tags.add(t))
    if (k.phones === 'self') flows.filter((f) => f.name === k.path.split('/').pop()).forEach((f) => f.tags.forEach((t) => tags.add(t)))
    if (k.phones === 'match') {
      const own = featureWords(k.path)
      const together = new Set(coChanged(history, k.path, FLOW))
      for (const f of flows) if (together.has(f.name) || matches(f.name.replace(/\.ya?ml$/, ''), own)) f.tags.forEach((t) => tags.add(t))
      for (const t of new Set(flows.flatMap((f) => f.tags))) if (matches(t, own)) tags.add(t)
    }
  }
  const touchesPhones = phoneKinds.some((k) => k.area === 'phones')
  if (tier !== 'light' && (phoneKinds.length || tier === 'full')) tags.add('smoke')
  if (tier === 'light' && touchesPhones && !tags.size) tags.add('smoke')
  const known = new Set(flows.flatMap((f) => f.tags))
  return [...tags].filter((t) => known.has(t)).sort()
}

/** A file of the Android app, which its Gradle checks and instrumented tests are for. */
const isAndroid = (k) => k.path.startsWith('apps/android/')

/** Android's instrumented tests: the ones a change edits, and the ones its paths' words or history name. A unit test names none. */
const pickInstrumented = (runtime, classes, history) => {
  const own = runtime.filter((k) => isAndroid(k) && (k.area !== 'unit-tests' || k.path.startsWith(ANDROID_TESTS)))
  return classes.filter((name) => own.some((k) => k.path.match(INSTRUMENTED)?.[1] === name || matches(name, featureWords(k.path)) || coChanged(history, k.path, INSTRUMENTED).includes(name)))
}

/**
 * The command that has cloud CI run what a change picks of the tests no computer runs
 * (docs/guides/test-stack/in-the-cloud.md), or '': the host's in Rust, picked there by tools/host-tests.py, and
 * Android's flows CI can run, these instrumented tests and the Gradle checks.
 */
const pickCloud = (runtime, tier, flows, instrumented, history) => {
  const reaching = runtime.filter((k) => REACHES_ANDROID.test(k.path) && k.area !== 'unit-tests' && k.area !== 'tui')
  const tags = reaching.length ? pickTags(reaching, tier, flows.filter((f) => !f.notInCI), history) : []
  const options = [
    runtime.some((k) => k.path.startsWith('host/')) && '--rust',
    tags.length && `--tags ${tags.join(',')}`,
    instrumented.length && `--instrumented ${instrumented.join(',')}`,
    runtime.some(isAndroid) && '--gradle all',
  ].filter(Boolean)
  return options.length ? `node tools/cloud-tests.mjs ${options.join(' ')}` : ''
}

/**
 * The plan for a set of changed files. `files`: [{path, lines, versionOnly}]; `specs`: Playwright spec names
 * (`foo.spec.ts`); `flows`: Maestro flows [{name, tags, notInCI}]; `classes`: Android's instrumented tests;
 * `history`: the file lists of earlier small commits; `lacks`: what this computer lacks to start the desktop app
 * (desktop-here.mjs). Pure, so tests feed it canned input.
 */
export const plan = ({ files, specs, flows, classes = [], history = [], force, atLeast, os = process.platform, lacks = null }) => {
  const changed = files.filter((f) => !f.versionOnly)
  const kinds = changed.map((f) => ({ ...f, ...classify(f.path) }))
  const runtime = kinds.filter((k) => !k.inert)
  const { tier, asked, reasons, areas, lines } = pickTier(runtime, changed, { force, atLeast })
  const desktop = pickSpecs(runtime, tier, specs, history)
  const instrumented = pickInstrumented(runtime, classes, history)
  // On another computer the iPhone's own code has no app to walk: a Mac walks it before the merge (tools/mac-walk.py).
  const phoneHere = (k) => k.phones !== 'none' && (os === 'darwin' || REACHES_ANDROID.test(k.path))
  // A caller that asks for more than light gets a walk of the flows its change names, even with no test picked. An
  // instrumented test runs on an emulator, which its pull request starts only at the end.
  const walk = (asked !== null && asked !== 'light') || instrumented.length > 0 || runtime.some((k) => k.specs !== 'none' || phoneHere(k))
  if (!walk && runtime.some((k) => k.phones !== 'none')) reasons.push('nothing to walk here: only a Mac runs the iPhone app, and the merge gate asks one for it')
  return {
    tier,
    reasons,
    areas,
    lines,
    files: changed.map((f) => f.path),
    // Whether anything but docs (and a version bump) changed: if not, the workflow has nothing to walk or review.
    code: kinds.some((k) => k.area !== 'docs'),
    size: sizeOf(files),
    subagents: SUBAGENTS[tier],
    e2e: {
      walk,
      // A computer tests its own app, a Mac the iPhone's too, on its simulator; Android and the host's Rust are cloud
      // CI's, whatever the computer (docs/guides/test-stack/who-tests-what.md).
      app: { darwin: 'macos', win32: 'windows' }[os] ?? 'linux',
      wholeSuite: desktop.whole,
      specs: desktop.specs,
      lacks: ((desktop.whole || desktop.specs.length) && lacks) || '',
      maestro: os === 'darwin' ? pickTags(runtime, tier, flows, history) : [],
      // With nothing to walk, the pull request opens at once, and its push runs the same Rust tests and Gradle checks.
      cloud: walk ? pickCloud(runtime, tier, flows, instrumented, history) : '',
      unmapped: desktop.unmapped,
    },
  }
}

// ---- Reading the worktree ----

// A git hook sets GIT_DIR, GIT_INDEX_FILE and the like, and they beat `-C`: a git call meant for `dir` would then run
// against the hook's repository instead (a scratch `git init` once turned the shared checkout bare). Drop them.
export const gitEnv = Object.fromEntries(
  Object.entries(process.env).filter(([k]) => !/^GIT_(DIR|WORK_TREE|INDEX_FILE|COMMON_DIR|OBJECT_DIRECTORY|ALTERNATE_OBJECT_DIRECTORIES|PREFIX|NAMESPACE|CEILING_DIRECTORIES)$/.test(k)),
)
const git = (dir, ...a) => execFileSync('git', ['-C', dir, ...a], { encoding: 'utf8', maxBuffer: 64 << 20, env: gitEnv })

// The lines tools/bump-version.py writes (its SPOTS), by file: a change made only of these is a version bump.
const VERSION_LINES = {
  'apps/project.yml': /^\s*MARKETING_VERSION: [\d.]+$/,
  'apps/Codync.xcodeproj/project.pbxproj': /^\s*MARKETING_VERSION = [\d.]+;$/,
  'host/Cargo.toml': /^version = "[\d.]+"$/,
  'host/Cargo.lock': /^version = "[\d.]+"$/,
  'apps/desktop/package.json': /^ {2}"version": "[\d.]+",$/,
  'apps/desktop/package-lock.json': /^\s*"version": "[\d.]+",$/,
}

/** Whether a unified diff (`-U0`) of `path` changes only its version lines. */
export const versionOnly = (path, diff) => {
  const pattern = VERSION_LINES[path]
  if (!pattern) return false
  const body = diff.split('\n').filter((l) => /^[+-]/.test(l) && !/^(\+\+\+|---) /.test(l))
  return body.length > 0 && body.every((l) => pattern.test(l.slice(1)))
}

/** Where a worktree's change starts: the merge base with `base`, so commits added to `base` since don't count. */
export const forkPoint = (dir, base) => git(dir, 'merge-base', base, 'HEAD').trim()

/**
 * Changed files with their changed line counts: since `from` (committed and uncommitted, plus untracked files), or,
 * with `commit`, that commit alone.
 */
export const changedFiles = (dir, from, commit) => {
  const range = commit ? [`${commit}^`, commit] : [from]
  const out = new Map()
  for (const line of git(dir, 'diff', '--numstat', ...range).split('\n').filter(Boolean)) {
    const [add, del, ...rest] = line.split('\t')
    const path = rest.join('\t').replace(/^(.*)\{.* => (.*)\}(.*)$/, '$1$2$3').replace(/^.* => /, '')
    out.set(path, { path, lines: (Number(add) || 0) + (Number(del) || 0) })
  }
  const untracked = commit ? '' : git(dir, 'ls-files', '--others', '--exclude-standard')
  for (const path of untracked.split('\n').filter(Boolean)) {
    let lines = 1
    try {
      lines = readFileSync(join(dir, path), 'utf8').split('\n').length
    } catch {
      // Unreadable (a socket, a broken link): count it as one line.
    }
    out.set(path, { path, lines })
  }
  // A version bump touches packaging files on version lines only: not a packaging change.
  for (const f of out.values()) {
    if (VERSION_LINES[f.path]) f.versionOnly = versionOnly(f.path, git(dir, 'diff', '-U0', ...range, '--', f.path))
  }
  return [...out.values()]
}

/** File lists of the last commits before `ref` that touched at most HISTORY_FILES files. */
export const history = (dir, ref, count = 2000) =>
  git(dir, 'log', '--no-merges', '--format=tformat:@', '--name-only', `-${count}`, ref)
    .split('@\n')
    .map((c) => c.split('\n').filter(Boolean))
    .filter((files) => files.length && files.length <= HISTORY_FILES)

/** The classes of Android's instrumented tests in the checkout at `dir`. */
export const instrumentedTests = (dir) => {
  const folder = join(dir, ANDROID_TESTS)
  return existsSync(folder) ? readdirSync(folder, { recursive: true }).filter((f) => f.endsWith('Test.kt')).map((f) => basename(f, '.kt')) : []
}

export const inventory = (dir) => ({
  specs: readdirSync(join(dir, 'apps/desktop/e2e')).filter((f) => f.endsWith('.spec.ts')),
  flows: readdirSync(join(dir, 'apps/maestro'))
    .filter((f) => /\.ya?ml$/.test(f))
    .map((name) => ({ name, ...readFlow(readFileSync(join(dir, 'apps/maestro', name), 'utf8')) })),
  // `Live*` need a host a person sets up.
  classes: instrumentedTests(dir).filter((name) => !name.startsWith('Live')),
})

const FLAGS = ['base', 'tier', 'at-least', 'dir', 'commit', 'only']

const cli = () => {
  const args = process.argv.slice(2)
  for (let i = 0; i < args.length; i += 2) {
    if (!FLAGS.includes(args[i]?.replace(/^--/, '')) || !args[i].startsWith('--') || args[i + 1] === undefined) {
      throw new Error(`unknown or incomplete option ${args[i]}: takes ${FLAGS.map((f) => `--${f} <value>`).join(', ')}`)
    }
  }
  const opt = (name) => {
    const i = args.indexOf(`--${name}`)
    return i >= 0 ? args[i + 1] : undefined
  }
  const dir = resolve(opt('dir') ?? git(process.cwd(), 'rev-parse', '--show-toplevel').trim())
  const base = opt('base') ?? 'origin/dev'
  const force = opt('tier')
  const atLeast = opt('at-least')
  for (const t of [force, atLeast]) if (t && !TIERS.includes(t)) throw new Error(`--tier and --at-least take one of ${TIERS.join(', ')}`)
  const commit = opt('commit')
  const from = commit ? `${commit}^` : forkPoint(dir, base)
  // Some of the changed files alone: what a Mac walks of a change made elsewhere (tools/mac-walk.py).
  const only = opt('only')?.split(',')
  const files = changedFiles(dir, from, commit).filter((f) => !only || only.includes(f.path))
  console.log(JSON.stringify({ base: from, ...plan({ files, ...inventory(dir), history: history(dir, from), force, atLeast, lacks: desktopProblem() }) }, null, 2))
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) cli()
