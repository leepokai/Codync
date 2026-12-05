import { existsSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import type { Page } from '@playwright/test'
import { join } from 'node:path'
import { localBots } from './app-model.ts'
import { removeRunTmp } from './run-tmp.ts'
import { type Agent, agents, api, attach, dropLoginProfile, isStandIn, sandbox } from './sandbox.ts'

// A spec deletes the bots and login profiles it made in its `finally`, but one stopped by its timeout never gets there,
// and a sandbox used for weeks piled up hundreds of bots (each one more row, more state to sync, slower specs) and a
// login profile per failed run (rows with the same name, which the next run's clicks couldn't tell apart). So a run
// notes when it started and which login profiles were there, and when it ends deletes the bots made since and the
// login profiles that weren't there. A run that never ended (killed, crashed) is cleaned up by the next one, which
// deletes only the bots made while the dead run was still alive (the note says when that was) and the stand-in agents'
// login profiles (only specs make those; a real agent's may be a person's signed-in account).

/** The run that owns the sandbox: its process, when it started and when it last said it was alive. */
type Note = { pid: number; startedAt: number; touchedAt: number }

const note = () => join(sandbox().home, 'e2e-run.json')
const readNote = () => (existsSync(note()) ? (JSON.parse(readFileSync(note(), 'utf8')) as Note) : null)
const writeNote = (run: Note) => writeFileSync(note(), JSON.stringify(run))

/** How often a run touches its note, and how long after the last touch it counts as dead. */
const TOUCH_MS = 30_000
const DEAD_AFTER_MS = 3 * TOUCH_MS

/** A name a spec stamped with `Date.now()`: made by a test, in a run before the note existed. */
const STAMPED = /\b1\d{12}\b/

function alive(run: Note) {
  if (Date.now() - run.touchedAt > DEAD_AFTER_MS) return false
  try {
    process.kill(run.pid, 0)
    return true
  } catch (error) {
    return (error as NodeJS.ErrnoException).code === 'EPERM'
  }
}

/** Runs `run` on the sandbox app's window, attached once for it. */
async function withPage<T>(run: (page: Page) => Promise<T>) {
  const { browser, page } = await attach()
  try {
    return await run(page)
  } finally {
    await browser.close()
  }
}

async function deleteBots(page: Page, made: (bot: { name: string; createdAt: number }) => boolean) {
  // The lead bot is the host's own, never a spec's.
  const gone = (await localBots(page)).filter((bot) => !bot.lead && made(bot))
  for (const bot of gone) await api(page, 'deleteBot', { botId: bot.id }).catch(() => {})
  return gone.length
}

/**
 * Removes the login profiles `made` picks, each once nothing holds it (`dropLoginProfile`); returns how many went and
 * the ids of the ones left, of any agent.
 */
async function deleteLoginProfiles(page: Page, made: (agent: Agent, profile: string) => boolean) {
  const all = (await agents(page)).flatMap((agent) => (agent.loginProfiles ?? []).map((profile) => ({ agent, id: profile.id })))
  const gone = all.filter(({ agent, id }) => made(agent, id))
  for (const { id } of gone) await dropLoginProfile(page, id).catch(() => {})
  return { removed: gone.length, kept: all.filter((profile) => !gone.includes(profile)).map(({ id }) => id) }
}

/** Cleaning up is housekeeping: when it can't run, the run goes on and says so, and nothing is deleted on a guess. */
async function tidy(what: string, step: () => Promise<void>) {
  await step().catch((error: unknown) => console.warn(`e2e: couldn't ${what}: ${error instanceof Error ? error.message : String(error)}`))
}

export default async function globalSetup() {
  const earlier = readNote()
  if (earlier && earlier.pid !== process.pid && alive(earlier)) {
    // Its bots are in use: deleting them would fail its specs, and its teardown cleans up after it.
    console.warn(`e2e: another run (pid ${earlier.pid}) is using this sandbox: its bots are left alone, and so are this run's`)
    return
  }
  let loginProfiles: string[] | undefined
  await tidy('attach to the sandbox app', () => withPage(async (page) => {
    await tidy('delete the bots earlier runs left', async () => {
      const deleted = await deleteBots(page, (bot) => STAMPED.test(bot.name) || (earlier !== null && bot.createdAt >= earlier.startedAt && bot.createdAt <= earlier.touchedAt + TOUCH_MS))
      if (deleted) console.log(`e2e: deleted ${deleted} bot(s) earlier runs left in the sandbox`)
    })
    await tidy('remove the login profiles earlier runs left', async () => {
      const { removed, kept } = await deleteLoginProfiles(page, isStandIn)
      if (removed) console.log(`e2e: removed ${removed} stand-in login profile(s) earlier runs left in the sandbox`)
      loginProfiles = kept
    })
  }))
  const run: Note = { pid: process.pid, startedAt: Date.now(), touchedAt: Date.now() }
  writeNote(run)
  const touch = setInterval(() => writeNote({ ...run, touchedAt: Date.now() }), TOUCH_MS).unref()

  let done: Promise<void> | undefined
  const teardown = () => (done ??= (async () => {
    clearInterval(touch)
    process.off('SIGTERM', stopped)
    // Another run may have taken the sandbox over after this one stopped touching its note.
    if (readNote()?.pid !== process.pid) return
    await tidy('attach to the sandbox app', () => withPage(async (page) => {
      await tidy("delete the bots this run's specs left", async () => {
        const deleted = await deleteBots(page, (bot) => bot.createdAt >= run.startedAt)
        if (deleted) console.log(`e2e: deleted ${deleted} bot(s) this run's specs left`)
      })
      const kept = loginProfiles
      if (kept) {
        await tidy("remove the login profiles this run's specs left", async () => {
          const { removed } = await deleteLoginProfiles(page, (_, profile) => !kept.includes(profile))
          if (removed) console.log(`e2e: removed ${removed} login profile(s) this run's specs left`)
        })
      }
    }))
    rmSync(note(), { force: true })
  })())
  // `timeout` stops a run with SIGTERM, which Playwright doesn't handle: clean up (its global teardown doesn't run
  // either), then end as the signal would have.
  const stopped = () => void teardown().finally(() => {
    removeRunTmp()
    process.exit(143)
  })
  process.once('SIGTERM', stopped)
  return teardown
}
