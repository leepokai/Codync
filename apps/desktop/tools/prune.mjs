// `npm run dev -- --prune`: a sandbox is only cleaned up once its Clerk test account is gone, so anything that can't
// be deleted keeps the sandbox folder (how a later --prune finds the account and the simulator again) and fails the run.
import { join } from 'node:path'
import { orphanTestAccounts } from '../src/shared/dev-sandbox.ts'

/** Whether a sandbox's worktree is gone: its folder, or its `.git` (what a removal cut short leaves; `exists` checks a path). */
export const worktreeGone = (worktree, exists) => !exists(join(worktree, '.git'))

/** Deletes each sandbox's Clerk test account and simulators, then its folder; false when any sandbox stayed. */
export async function pruneSandboxes(sandboxes, { deleteAccount, deleteSimulators, remove, log, error }) {
  let ok = true
  for (const s of sandboxes) {
    try {
      const account = await deleteAccount(s.name).catch(notDeleted('its Clerk test account'))
      const simulator = await deleteSimulators(s.name).catch(notDeleted('its simulator'))
      remove(s.home)
      log(`Deleted the sandbox ${s.name} (${s.home}), ${account ? 'its Clerk test account' : 'which had no Clerk test account'}${simulator ? ' and its simulator' : ''}`)
    } catch (e) {
      error(`Kept the sandbox ${s.name}: ${e.message}. Fix that, then run --prune again.`)
      ok = false
    }
  }
  return ok
}

/** Deletes the sandbox test accounts no sandbox folder here owns that are this computer's (`computer`: orphanTestAccounts; dryRun only names them); false when they couldn't be listed or deleted. `sandboxNames` is read again after the listing and before each delete, so a sandbox that starts meanwhile keeps its account. */
export async function pruneOrphanAccounts(sandboxNames, { computer, listUsers, deleteUser, log, error }, { dryRun }) {
  let orphans, here
  try {
    here = computer()
    orphans = orphanTestAccounts(await listUsers(), sandboxNames(), here)
  } catch (e) {
    error(`Clerk test accounts weren't checked (${e.message}).`)
    return false
  }
  let ok = true
  for (const user of orphans) {
    const { id, emails } = user
    if (orphanTestAccounts([user], sandboxNames(), here).length === 0) continue
    if (dryRun) {
      log(`Clerk test account without a sandbox here: ${emails.join(', ')} (--prune deletes it)`)
      continue
    }
    try {
      await deleteUser(id)
      log(`Deleted the Clerk test account ${emails.join(', ')}, which no sandbox here owns`)
    } catch (e) {
      error(`The Clerk test account ${emails.join(', ')} wasn't deleted (${e.message}).`)
      ok = false
    }
  }
  return ok
}

const notDeleted = (what) => (e) => {
  throw new Error(`${what} wasn't deleted (${e.message})`)
}
