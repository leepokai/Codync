// What this computer lacks to run the desktop app's specs (after-code-change/plan.mjs says it with the specs it picks).
// How to get it on Linux: docs/guides/test-stack/desktop.md#on-a-linux-computer.
import { existsSync, readFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { fileURLToPath } from 'node:url'

/** Where apps/desktop/tools/codync-dev-app.apparmor goes, which lets a checkout's Electron make its sandbox. */
const PROFILE = '/etc/apparmor.d/codync-dev-app'
/** `1` where Ubuntu (23.10 and later) keeps user namespaces, which that sandbox is made of, from programs no profile names. */
const RESTRICTED = '/proc/sys/kernel/apparmor_restrict_unprivileged_userns'
const CHECKOUT = fileURLToPath(new URL('..', import.meta.url))
/** The folders whose checkouts the profile names: its `@{HOME}`, which is every folder in /home unless someone set it. */
const HOMES = ['/home/', join(homedir(), '/')]

/** Why the app can't start on this computer, or null. */
export function desktopProblem({ os = process.platform, env = process.env, uid = process.getuid?.(), checkout = CHECKOUT, restricted = RESTRICTED, profile = PROFILE } = {}) {
  if (os !== 'linux') return null
  if (uid === 0) return "Electron doesn't start as root: work as another user"
  if (!env.DISPLAY && !env.WAYLAND_DISPLAY) return 'no display: start `Xvfb`, and set `DISPLAY`'
  if (!existsSync(restricted) || readFileSync(restricted, 'utf8').trim() !== '1') return null
  if (!existsSync(profile)) return `AppArmor keeps the app's sandbox from starting: install ${PROFILE}`
  if (!HOMES.some((home) => checkout.startsWith(home))) return `AppArmor lets the app start only from a checkout in your home folder, not from ${checkout}`
  return null
}
