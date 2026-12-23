// The Android app's pictures: the app itself on made-up data, drawn by Android's own code on this computer's JVM
// (Robolectric, apps/android/app/src/test/kotlin/com/codync/android/screenshots), so without an emulator. A minute a side
// and the time a build takes. Needs what building the app needs (apps/android/README.md).
import { spawnSync } from 'node:child_process'
import { copyFileSync, existsSync } from 'node:fs'
import { join } from 'node:path'
import { command as drive } from './command.mjs'

/** What can change a picture, and (`except`) what in there can't. */
export const sources = ['apps/android', 'apps/ios/Kit/Sources/CodyncKit/Resources/Languages',
  'apps/ios/Kit/Sources/CodyncUI/Resources/Announcements', 'docs/reference/fixtures/ui-story.json']
export const except = ['apps/android/*.md', 'apps/android/config', 'apps/android/tools', 'apps/android/*/src/androidTest/**',
  'apps/android/app/src/releaseAcceptance', 'apps/android/app/src/test/kotlin/com/codync/android/*.kt',
  'apps/android/core/src/test', 'apps/android/design/src/test']

/** The JDK writes the dates and names the time zones; everything else comes with the app's build. */
export const drawnBy = () => spawnSync(process.env.JAVA_HOME ? join(process.env.JAVA_HOME, 'bin/java') : 'java', ['-version'], { encoding: 'utf8' }).stderr

/** Writes the pictures of the checkout at `root` to `out`; `head`, the checkout of the change, lends its SDK's place. */
export async function take(root, out, head, { signal } = {}) {
  const app = join(root, 'apps/android')
  if (!existsSync(join(app, 'app/src/test/kotlin/com/codync/android/screenshots'))) return
  const sdk = join(head, 'apps/android/local.properties')
  if (root !== head && existsSync(sdk)) copyFileSync(sdk, join(app, 'local.properties'))
  // In CI a download that fails is tried again; what the two sides build alike is built once.
  const gradle = process.env.CI ? join(head, 'tools/ci-gradle.sh') : join(app, 'gradlew')
  try {
    await drive(gradle, [':app:testDebugUnitTest', `-PuiScreenshots=${out}`, '--build-cache'],
      { cwd: app, signal })
  } catch (error) {
    signal?.throwIfAborted()
    console.error((error.output || error.message).replace(/^> Task .*\n/gm, ''))
    throw new Error(`The Android screens could not be drawn in ${app}`)
  }
}
