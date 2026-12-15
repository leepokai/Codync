// A CI job's last step, run even when the job failed or was cancelled (`if: always()` in desktop-e2e.yml and
// android-e2e.yml): `node tools/ci-account-cleanup.mjs <sandbox name>` deletes that run's Clerk test account, then
// sweeps the CI test accounts older runs left behind (a run killed before this step), so the development instance
// never fills to Clerk's user limit. Needs CODYNC_CLERK_SECRET_KEY; exits non-zero when anything wasn't deleted.
import { staleCiAccounts } from '../src/shared/dev-sandbox.ts'
import { deleteTestAccount, deleteUser, listUsers } from './dev-account.mjs'

const name = process.argv[2]
if (!name) throw new Error('usage: ci-account-cleanup.mjs <sandbox name>')

console.log((await deleteTestAccount(name)) ? `Deleted this run's test account (${name}).` : `This run had no test account (${name}).`)
const stale = staleCiAccounts(await listUsers())
for (const { id } of stale) await deleteUser(id)
console.log(`Deleted ${stale.length} CI test account(s) older runs left behind.`)
