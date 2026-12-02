import { existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { api, attach, localBots, sandbox } from './sandbox.ts'

// A spec deletes the bots it made in its `finally`, but one stopped by its timeout never gets there, and a sandbox
// used for weeks piled up hundreds of them (each one more row, more state to sync, slower specs). So a run notes the
// bots the sandbox had when it started, and deletes every other one when it ends; a run that never ended (killed,
// crashed) is cleaned up by the next one from the same note.

/** The note: the ids of the bots the sandbox had before the run. */
const note = () => join(sandbox().home, 'e2e-bots-before.json')

/** A name a spec stamped with `Date.now()`: made by a test, from runs before the note existed. */
const STAMPED = /\b1\d{12}\b/

async function deleteBots(keep: (bot: { id: string; name: string }) => boolean) {
  const { browser, page } = await attach()
  try {
    // The lead bot is the host's own, never a spec's.
    const gone = (await localBots(page)).filter((bot) => !bot.lead && !keep(bot))
    for (const bot of gone) await api(page, 'deleteBot', { botId: bot.id }).catch(() => {})
    return { left: (await localBots(page)).map((bot) => bot.id), deleted: gone.length }
  } finally {
    await browser.close()
  }
}

/** Cleaning up is housekeeping: when it can't run, the run goes on and says so, and nothing is deleted on a guess. */
async function tidy(what: string, step: () => Promise<void>) {
  await step().catch((error: unknown) => console.warn(`e2e: couldn't ${what}: ${error instanceof Error ? error.message : String(error)}`))
}

export default async function globalSetup() {
  let noted = false
  await tidy('delete the bots earlier runs left', async () => {
    const before = existsSync(note()) ? new Set(JSON.parse(readFileSync(note(), 'utf8')) as string[]) : null
    const { left, deleted } = await deleteBots((bot) => (before ? before.has(bot.id) : true) && !STAMPED.test(bot.name))
    if (deleted) console.log(`e2e: deleted ${deleted} bot(s) earlier runs left in the sandbox`)
    writeFileSync(note(), JSON.stringify(left))
    noted = true
  })
  return async () => {
    if (!noted) return
    await tidy("delete the bots this run's specs left", async () => {
      const kept = new Set(JSON.parse(readFileSync(note(), 'utf8')) as string[])
      const { deleted } = await deleteBots((bot) => kept.has(bot.id))
      if (deleted) console.log(`e2e: deleted ${deleted} bot(s) this run's specs left`)
      rmSync(note(), { force: true })
    })
  }
}
