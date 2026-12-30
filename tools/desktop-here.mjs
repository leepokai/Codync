// What this computer lacks to run the desktop app's specs (after-code-change/plan.mjs says it with the specs it picks).
// How to get it on Linux: docs/guides/test-stack/desktop.md#on-a-linux-computer.
import { existsSync, readFileSync } from 'node:fs'

/** Where apps/desktop/tools/codync-dev-app.apparmor goes, which lets a checkout's Electron make its sandbox. */
const PROFILE = '/etc/apparmor.d/codync-dev-app'
/** `1` where Ubuntu (23.10 and later) keeps user namespaces, which that sandbox is made of, from programs no profile names. */
const RESTRICTED = '/proc/sys/kernel/apparmor_restrict_unprivileged_userns'

/** Why the app can't start on this computer, or null. */
export function desktopProblem({ os = process.platform, env = process.env, uid = process.getuid?.(), restricted = RESTRICTED, profile = PROFILE } = {}) {
  if (os !== 'linux') return null
  if (uid === 0) return "Electron doesn't start as root: work as another user"
  if (!env.DISPLAY && !env.WAYLAND_DISPLAY) return 'no display: start `Xvfb`, and set `DISPLAY`'
  if (existsSync(restricted) && readFileSync(restricted, 'utf8').trim() === '1' && !existsSync(profile)) return `AppArmor keeps the app's sandbox from starting: install ${PROFILE}`
  return null
}
