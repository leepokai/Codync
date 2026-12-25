// The computer's side of `usage-logins.yaml`: Claude Code shown in Usage limits, and an account login profile of it marked
// signed in in the sandbox host's own store, as apps/desktop/e2e/usage-logins.spec.ts does. Nobody signs in, no
// account is read, and Claude Code needn't be installed: the flow posts the limits itself.
//   node apps/maestro/usage-logins-setup.mjs <sandbox port> "$(cat ~/.codync-dev-<sandbox name>/token)" ~/.codync-dev-<sandbox name>
import { join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import { until } from '../../tools/until.mjs'
import { api, home, leavingNothing } from './setup-host.mjs'

/** Runs `sql` in the host's store, waiting its turn while the host writes there. */
const store = (sql, ...values) => {
  const db = new DatabaseSync(join(home, 'codync.db'), { timeout: 10_000 })
  try {
    return db.prepare(sql).all(...values)
  } finally {
    db.close()
  }
}
const SHOWN = 'usage.shown.claude'
const [shownBefore] = store('SELECT v FROM kv WHERE k = ?', SHOWN)
let loginProfile = null

leavingNothing(async () => {
  // Refused while a usage check still runs on the login profile.
  const removed = () => api('removeLoginProfile', { loginProfile }).catch(() => null)
  if (loginProfile) await until(removed, { timeout: 20_000, what: 'the login profile removed' }).catch(console.error)
  // Back to the sandbox's own choice: none, unless it had made one.
  if (shownBefore) store('UPDATE kv SET v = ? WHERE k = ?', shownBefore.v, SHOWN)
  else store('DELETE FROM kv WHERE k = ?', SHOWN)
  await api('usage', { refresh: true }).catch(() => {})
})

await api('setUsageShown', { id: 'claude', shown: true })
loginProfile = (await api('addLoginProfile', { backend: 'claude', kind: 'account' })).loginProfile.id
const [{ v }] = store("SELECT v FROM kv WHERE k = 'login-profiles'")
const profiles = JSON.parse(v).map((p) => (p.id === loginProfile ? { ...p, signedIn: true } : p))
store("UPDATE kv SET v = ? WHERE k = 'login-profiles'", JSON.stringify(profiles))
console.log(`-e LOGIN_PROFILE=${loginProfile}`)
// Stay up until the runner stops it.
setInterval(() => {}, 1 << 30)
