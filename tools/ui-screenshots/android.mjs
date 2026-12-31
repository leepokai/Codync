// The Android app's pictures: the app itself on made-up data, drawn by Android's own code on this computer's JVM
// (Robolectric, apps/android/app/src/test/kotlin/com/codync/android/screenshots), so without an emulator. A minute a side
// and the time a build takes; their texts are measured in about three. Needs what building the app needs
// (apps/android/README.md). Only the cloud draws them, when asked: `node tools/cloud-tests.mjs --pictures` or `--text-fit`
// (tools/android-here.mjs says why).
import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync } from 'node:fs'
import { join } from 'node:path'
import { mustBeAllowed } from '../android-here.mjs'
import { takeHeavyTurn } from '../work-queue.mjs'
import { command } from './command.mjs'

/** What can change a picture, or what its texts are measured on, and (`except`) what in there can't. */
export const sources = ['apps/android', 'apps/ios/Kit/Sources/CodyncKit/Resources/Languages',
  'apps/ios/Kit/Sources/CodyncUI/Resources/Announcements', 'docs/reference/fixtures/ui-story.json', 'docs/reference/fixtures/long-words.json']
export const except = ['apps/android/*.md', 'apps/android/config', 'apps/android/tools', 'apps/android/*/src/androidTest/**',
  'apps/android/app/src/releaseAcceptance', 'apps/android/app/src/test/kotlin/com/codync/android/*.kt',
  'apps/android/core/src/test', 'apps/android/design/src/test']

/** The JDK writes the dates and names the time zones; everything else comes with the app's build. */
export const drawnBy = () => spawnSync(process.env.JAVA_HOME ? join(process.env.JAVA_HOME, 'bin/java') : 'java', ['-version'], { encoding: 'utf8' }).stderr

/** Does `work` in its turn with this computer's other heavy work. */
async function inTurn(signal, work) {
  mustBeAllowed('Drawing the Android screens')
  const turn = await takeHeavyTurn('Android screens', { signal })
  try {
    await work()
  } finally {
    turn.leave()
  }
}

/** Has the screens' tests of the checkout at `root` write to `out`. */
async function draw(root, out, head, signal, ...options) {
  const app = join(root, 'apps/android')
  // In CI a download that fails is tried again; what the two sides build alike is built once.
  const gradle = process.env.CI ? join(head, 'tools/ci-gradle.sh') : join(app, 'gradlew')
  await command(gradle, [':app:testDebugUnitTest', `-PuiScreenshots=${out}`, ...options, '--build-cache'],
    { cwd: app, signal, said: (output) => output.replace(/^> Task .*\n/gm, '') })
}

/** Measures the texts on the screens of the checkout at `root` (TextFit.kt); a picture of what doesn't fit goes to `out`. */
export async function measure(root, out, { signal } = {}) {
  const failed = []
  await inTurn(signal, async () => {
    // In long words also when the story as it is has something: one fix then takes all of it.
    for (const words of ['story', 'long']) await draw(root, out, root, signal, `-PtextFit=${words}`).catch((error) => failed.push(error))
  })
  signal?.throwIfAborted()
  if (failed.length) throw failed[0]
}

/** Writes the pictures of the checkout at `root` to `out`; `head`, the checkout of the change, lends its SDK's place. */
export async function take(root, out, head, { signal } = {}) {
  const app = join(root, 'apps/android')
  if (!existsSync(join(app, 'app/src/test/kotlin/com/codync/android/screenshots'))) return
  const sdk = join(head, 'apps/android/local.properties')
  if (root !== head && existsSync(sdk)) copyFileSync(sdk, join(app, 'local.properties'))
  await inTurn(signal, () => draw(root, out, head, signal))
}
