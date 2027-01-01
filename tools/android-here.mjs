// Android doesn't run on this computer, whichever it is: cloud CI builds and tests it (docs/guides/test-stack/in-the-cloud.md).
// An emulator holds 3 to 7 GB of a computer that several worktrees share and Gradle's Java about 2 more, a cloud VM
// usually has no KVM to run one on, and a Linux runner is there within seconds. What starts either asks here:
// android-emulator.mjs, the screens' pictures (ui-screenshots/android.mjs), Claude Code's hook (hooks/bash-guard.mjs),
// and apps/android/settings.gradle.kts, which can't import this and says the same.

/** Set to why, it lets one command run Android here. */
export const SWITCH = 'CODYNC_ANDROID_HERE'

const CLOUD = 'Commit, push, and run it there: `node tools/cloud-tests.mjs --tags <tags>`, or `--flows <file>.yaml`, `--instrumented <Class>`, `--gradle all`, `--pictures`, `--text-fit` (docs/guides/test-stack/in-the-cloud.md).'

/** Why `what` (an emulator, Gradle) doesn't start here, and what to do instead; null in CI, and with a reason given. */
export function androidRefusal(what, env = process.env) {
  if (env.CI || env[SWITCH]?.trim()) return null
  return `${what} doesn't start here: cloud CI builds and tests Android, whatever computer a change is made on. ${CLOUD} Only when the maintainer asked for a run on this computer, the cloud can't show the fault, or you may not start its runs (a fork, whose pull request CI tests by itself): \`${SWITCH}='<which of these, and why>'\` before the command.`
}

/** Throws that refusal; where the switch allowed it, says why on stderr. */
export function mustBeAllowed(what) {
  const refusal = androidRefusal(what)
  if (refusal) throw new Error(refusal)
  if (!process.env.CI) console.error(`${what} on this computer: ${process.env[SWITCH]}`)
}
