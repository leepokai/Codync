// Whether Android may run on this computer: on a Mac it runs in cloud CI instead (docs/guides/test-stack/android-in-the-cloud.md).
// An emulator holds 3 to 7 GB of a Mac that several worktrees share, Gradle's Java about 2 more, and a Linux runner is
// there within seconds. What starts either asks here: android-emulator.mjs, the screens' pictures
// (ui-screenshots/android.mjs), Claude Code's hook (hooks/bash-guard.mjs), and apps/android/settings.gradle.kts, which
// can't import this and says the same.

/** Set to why, it lets one command run Android on a Mac. */
export const SWITCH = 'CODYNC_ANDROID_HERE'

const CLOUD = 'Commit, push, and run it there: `node tools/android-cloud.mjs --tags <tags>`, or `--flows <file>.yaml`, `--instrumented <Class>`, `--gradle all` (docs/guides/test-stack/android-in-the-cloud.md).'

/** Why `what` (an emulator, Gradle) doesn't start on this computer, and what to do instead; null where it may. */
export function androidRefusal(what, { env = process.env, os = process.platform } = {}) {
  if (os !== 'darwin' || env.CI || env[SWITCH]?.trim()) return null
  return `${what} doesn't start on a Mac: Android is built and tested in cloud CI. ${CLOUD} Only when the maintainer asked for a run on this Mac, or the cloud can't show the fault: \`${SWITCH}='<which of the two, and why>'\` before the command.`
}

/** Throws that refusal; where the switch allowed it, says why on stderr. */
export function mustBeAllowed(what) {
  const refusal = androidRefusal(what)
  if (refusal) throw new Error(refusal)
  if (process.platform === 'darwin' && !process.env.CI) console.error(`${what} on this Mac: ${process.env[SWITCH]}`)
}
