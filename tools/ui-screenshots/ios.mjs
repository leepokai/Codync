// The iPhone app's pictures: the app itself on made-up data, driven by a UI test (apps/ios-screenshots) in a simulator
// that is made for the run and deleted after it. A few minutes a side. Its build stays in build/dd, as any other's, with
// the app calling itself 9.0.0 until the next one.
import { execFile, execFileSync } from 'node:child_process'
import { existsSync, globSync, mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { basename, join, resolve } from 'node:path'
import { promisify } from 'node:util'
import { sandboxName } from '../../apps/desktop/src/shared/dev-sandbox.ts'
import { iosSimulator } from '../ios-simulator.mjs'
import { command } from './command.mjs'
import { until } from '../until.mjs'
import { takeTurn } from '../work-queue.mjs'

/**
 * What can change a picture, or what its texts are measured on, and (`except`) what in there can't. The project file isn't
 * here: every version bump changes it, and a change of what it builds comes with one of these.
 */
export const sources = ['apps/ios', 'apps/ios-screenshots', 'apps/Codync.xcodeproj/project.xcworkspace', 'docs/reference/fixtures/ui-story.json', 'docs/reference/fixtures/long-words.json']
export const except = ['apps/ios/Kit/Tests', 'apps/ios/NotificationService', 'apps/ios/Share', 'apps/ios/Widgets', 'apps/ios/WhatsNew.md', 'apps/ios/.swiftlint.yml']

const APP = 'com.pokai.Codync.ios.dev'
/** A clock that stands still, loaded into the app. */
const CLOCK = join(import.meta.dirname, 'story-clock.c')
const STEADY = {
  env: {
    // Glass is drawn from shapes kept from earlier drawings otherwise, so its edges depend on what was on screen before.
    CA_DISABLE_SDF_CACHE: '1', CA_DISABLE_SDF_INTERFRAME_CACHE: '1',
    // A shader that isn't compiled yet, as after each time the app empties the render server, has a rough one stand in
    // for it until it is: how much of a picture that one draws depends on how busy the computer is.
    CA_DISABLE_GENERIC_SHADERS: '1',
  },
  // It downloads gigabytes of iOS's data after a first boot, in no order; while it did, a line of text broke elsewhere.
  without: ['com.apple.mobileassetd'],
}

/** Xcode, the installed versions of iOS and the tools that draw. */
export function drawnBy() {
  const said = (...args) => execFileSync('xcrun', args, { encoding: 'utf8' })
  const { runtimes } = JSON.parse(said('simctl', 'list', 'runtimes', 'available', '--json'))
  const tools = [import.meta.filename, CLOCK, resolve(import.meta.dirname, '../ios-simulator.mjs')].map((file) => readFileSync(file, 'utf8'))
  return JSON.stringify([said('xcodebuild', '-version'), runtimes.map((runtime) => runtime.buildversion), tools])
}

/**
 * First boot can reset accessibility after bootstatus returns. Wait for the reset and check both writes. A simulator that
 * has just booted may leave a question unanswered for longer than `patience` ms: it isn't ready yet, and is asked again.
 */
async function steady(udid, signal, timeout, patience) {
  const defaults = async (action, key, ...args) => {
    try {
      return (await promisify(execFile)('xcrun', ['simctl', 'spawn', udid, 'defaults', action, 'com.apple.Accessibility', key, ...args], { signal, timeout: patience })).stdout.trim()
    } catch (error) {
      if (signal.aborted || !error.killed) throw error
      return null // No answer in time.
    }
  }
  const answered = (action, key, ...args) => until(async () => {
    const answer = await defaults(action, key, ...args)
    return answer !== null && { answer }
  }, { timeout, what: `an answer about ${key}` })
  const reset = 'AXSDidResetD22Preferences'
  await until(async () => {
    try {
      return await defaults('read', reset) === '1'
    } catch (error) {
      if (error.code !== 1) throw error
      return false // defaults read exits 1 while the preference is missing.
    }
  }, { timeout, what: reset })
  const settings = ['ReduceMotionEnabled', 'PrefersNonBlinkingCursorIndicator']
  for (const key of settings) await answered('write', key, '-bool', 'true')
  for (const key of settings) if ((await answered('read', key)).answer !== '1') throw new Error(`${key} is off after setting it`)
}

/** Writes the pictures of the checkout at `root` to `out`; `head`, the checkout of the change, names the simulator. */
export const take = (root, out, head, options) => walk(root, out, head, ['testLight', 'testDark'], options)

/** Measures the texts on the screens of the checkout at `root`; a picture of each that doesn't fit goes to `out`. */
export const measure = (root, out, options) => walk(root, out, root, ['testTextFits', 'testLongTextFits'], options)

/** Has the UI test's `tests` go over the screens of the checkout at `root`; what they write goes to `out`. */
async function walk(root, out, head, tests, { signal = new AbortController().signal, resetTimeout = 120_000, patience = 10_000 } = {}) {
  if (!existsSync(join(root, 'apps/ios-screenshots'))) return
  const problem = iosSimulator.problem()
  if (problem) throw new Error(problem)

  const own = mkdtempSync(join(tmpdir(), 'ui-screenshots-ios-'))
  const simulator = `${iosSimulator.prefix}${sandboxName(basename(head))}-pictures`
  let turn
  const run = async (file, args, env) => {
    const output = await command(file, args, { cwd: root, maxBuffer: 1 << 28, signal, env,
      said: (output) => output.match(/^.*error: .*$/gm)?.join('\n') ?? output })
    // A screen that needed a second try (Screenshots.swift).
    for (const line of output.match(/^Tried again: .*$/gm) ?? []) console.error(line)
  }
  try {
    const clock = join(own, 'clock.dylib')
    await run('xcrun', ['--sdk', 'iphonesimulator', 'clang', '-target', 'arm64-apple-ios26.0-simulator', '-dynamiclib', '-framework', 'CoreFoundation', '-lobjc', '-o', clock, CLOCK])
    const built = await build(root, run)
    // The simulator runs only once there is something to draw, and counts as one of the phones this computer runs at once.
    turn = await takeTurn({ sandbox: simulator, phones: [simulator], label: `${simulator} (pictures)` }, { signal, say: console.error })
    // Made new, so nothing an earlier run or anyone else did to it is in a picture.
    iosSimulator.remove(simulator)
    const udid = iosSimulator.start(simulator, STEADY)
    // A call shows what it says without the microphone, instead of iOS asking for it.
    await run('xcrun', ['simctl', 'privacy', udid, 'revoke', 'microphone', APP])
    await steady(udid, signal, resetTimeout, patience)
    const only = tests.map((test) => `-only-testing:Screenshots/Screenshots/${test}`)
    await run('xcodebuild', ['test-without-building', '-xctestrun', built, '-destination', `id=${udid}`, '-parallel-testing-enabled', 'NO', ...only, '-resultBundlePath', join(own, 'result.xcresult')], {
      TEST_RUNNER_CODYNC_SCREENSHOTS_DIR: out,
      TEST_RUNNER_CODYNC_UI_STORY: join(root, 'docs/reference/fixtures/ui-story.json'),
      TEST_RUNNER_CODYNC_STORY_CLOCK: clock,
    })
  } finally {
    try {
      if (turn) iosSimulator.remove(simulator)
    } finally {
      try { turn?.leave() } finally { rmSync(own, { recursive: true, force: true }) }
    }
  }
}

/** Builds the app and its UI test, and says where the test is. */
async function build(root, run) {
  const products = join(root, 'build/dd/Build/Products')
  const tests = () => globSync('Screenshots_*.xctestrun', { cwd: products })
  // One another Xcode built is called otherwise.
  for (const old of tests()) rmSync(join(products, old))
  await run('tools/xcodebuild.sh', ['build-for-testing', '-quiet', '-project', 'apps/Codync.xcodeproj', '-scheme', 'Screenshots', '-derivedDataPath', 'build/dd', '-destination', 'generic/platform=iOS Simulator', 'ARCHS=arm64', 'ONLY_ACTIVE_ARCH=YES', 'CODE_SIGN_IDENTITY=-', 'DEVELOPMENT_TEAM=', 'MARKETING_VERSION=9.0.0'])
  return join(products, tests()[0])
}
