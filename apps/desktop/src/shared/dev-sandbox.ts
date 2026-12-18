// `npm run dev` in a linked worktree runs a sandbox beside the main checkout's Codync Dev: its own
// host data (`~/.codync-dev-<name>`), port, app data and host process (tools/dev.mjs).

export const SANDBOX_PREFIX = '.codync-dev-'

/** A worktree folder name made safe for a data folder and a window title. */
export const sandboxName = (folder: string) => folder.replace(/[^A-Za-z0-9._-]+/g, '-')

/** The iPhone simulator a sandbox tests on, its own so nothing from another test (keys, sign-in, pairings) carries over; `--prune` deletes it with the sandbox. */
export const sandboxSimulator = (name: string) => `Codync ${name}`

/** Ports for sandboxes, lowest first, without the ones other sandboxes hold; 19222/19223 stay with Codync and Codync Dev. */
export function sandboxPorts(claimed: Iterable<number>): number[] {
  const taken = new Set(claimed)
  return Array.from({ length: 100 }, (_, i) => 19300 + i).filter((port) => !taken.has(port))
}

/** The cloud a sandbox uses: the dev cloud with `--cloud`; its own local cloud with `--local-cloud`, and by default on a branch that changes cloud/ (not on Windows, where it doesn't run yet: tools/local-cloud.mjs); else none. */
export function sandboxCloudMode(o: { cloud?: boolean; localCloud?: boolean; changesCloud: boolean; windows: boolean }): 'dev' | 'local' | 'off' {
  if (o.cloud) return 'dev'
  return o.localCloud || (o.changesCloud && !o.windows) ? 'local' : 'off'
}

/** The Clerk development secret key a sandbox may use: the environment's, else the `.env` file's `CODYNC_CLERK_SECRET_KEY`; null when neither is set. Anything but an `sk_test_` key throws, so production is never reached. */
export function devClerkSecretKey(fromEnv: string | undefined, envFile: string | undefined) {
  const raw = fromEnv ?? /^CODYNC_CLERK_SECRET_KEY=(.+)$/m.exec(envFile ?? '')?.[1] ?? ''
  const key = raw.trim().replace(/^["']|["']$/g, '')
  if (key && !key.startsWith('sk_test_')) throw new Error('CODYNC_CLERK_SECRET_KEY must be the development instance key (sk_test_...).')
  return key || null
}

/** The Clerk test account a sandbox signs into (tools/dev-account.mjs). */
export const testAccountEmail = (name: string) => `sandbox-${name}+clerk_test@example.com`

const TEST_ACCOUNT = /^sandbox-.+\+clerk_test@example\.com$/i

/** A CI run's own account (`desktop-e2e.yml` names its sandbox `ci-…`): no computer here has its folder while it runs. */
const CI_ACCOUNT = /^sandbox-ci-/i
/** Longer than any CI job: after this, a CI account is one its run failed to delete. */
const CI_ACCOUNT_LIFETIME = 2 * 60 * 60 * 1000

/** An account another computer's sandbox uses (or an untagged one, made before accounts named their computer) is that computer's to delete with its sandbox; this one deletes it only after it has been idle this long, so a computer that went away leaves nothing behind for good. */
const FOREIGN_ACCOUNT_IDLE = 14 * 24 * 60 * 60 * 1000

/** A Clerk user: `computer` is the computer whose sandbox made or last used the account (its public metadata), `lastActiveAt` when it was last created, updated, signed into or active. */
type ClerkUser = { id: string; emails: string[]; createdAt?: number; computer?: string; lastActiveAt?: number }

const isTestAccount = ({ emails }: ClerkUser) => emails.length > 0 && emails.every((e) => TEST_ACCOUNT.test(e))
const isCiAccount = ({ emails }: ClerkUser) => emails.some((e) => CI_ACCOUNT.test(e))
const isOld = ({ createdAt = 0 }: ClerkUser, now: number) => now - createdAt >= CI_ACCOUNT_LIFETIME
const isIdle = ({ createdAt = 0, lastActiveAt = 0 }: ClerkUser, now: number) => now - Math.max(createdAt, lastActiveAt) >= FOREIGN_ACCOUNT_IDLE

/** Whether this computer (`computer`) may delete a test account no sandbox folder here owns: a CI run's once that run is surely over, one of this computer's own sandboxes', or another computer's only once it has long been idle (its sandbox lives on that computer, not here). */
const isOurs = (user: ClerkUser, computer: string, now: number) =>
  isCiAccount(user) ? isOld(user, now) : user.computer === computer || isIdle(user, now)

/** The Clerk users `--prune` deletes: sandbox test accounts (every email a `sandbox-*+clerk_test` one) that no sandbox folder on this computer owns and that are this computer's to delete ([`isOurs`]). Any other user never matches. */
export function orphanTestAccounts<T extends ClerkUser>(users: T[], sandboxNames: string[], computer: string, now = Date.now()) {
  const owned = new Set(sandboxNames.map((name) => testAccountEmail(name).toLowerCase()))
  return users.filter((user) => isTestAccount(user) && !user.emails.some((e) => owned.has(e.toLowerCase())) && isOurs(user, computer, now))
}

/** The CI test accounts a run left behind (cancelled or killed before its cleanup step): `sandbox-ci-*` ones older than any CI job. What each CI cleanup sweeps, so they never pile up to Clerk's user limit. */
export function staleCiAccounts<T extends ClerkUser>(users: T[], now = Date.now()) {
  return users.filter((user) => isTestAccount(user) && user.emails.every((e) => CI_ACCOUNT.test(e)) && isOld(user, now))
}

/** `Codync Dev (feat-x)` for `~/.codync-dev-feat-x`; any other host data folder shows by its name. */
export function sandboxLabel(name: string, home: string) {
  const folder = home.split(/[\\/]/).filter(Boolean).pop() ?? home
  return `${name} (${folder.startsWith(SANDBOX_PREFIX) ? folder.slice(SANDBOX_PREFIX.length) : folder})`
}
