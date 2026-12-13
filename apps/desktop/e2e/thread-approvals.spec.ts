import { test, expect, type Page } from '@playwright/test'
import { existsSync, readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, sandbox, workAgent } from './sandbox.ts'

// A task's thread works in its bot's Approvals as they are now, not as they were when it started
// (docs/features/work.md, Approvals). The scripted agent host/tests/fixtures/work_agent.py, started with `modes`,
// lists Claude's modes, logs each switch to `modes.jsonl` and, in `bypassPermissions`, runs a `PERMISSION` brief's
// command without asking (its report says `bypassed`). A custom agent's modes aren't in the model panel's permission control, so
// the spec sets the mode with `updateBot`, the call the control makes.

interface Task { title: string; status: string; result?: string | null }
const workspace = (botId: string) => join(sandbox().home, 'bots', botId, 'workspace')
const work = async (page: Page, botId: string) => (await api<{ bot: { status: string; work: Task[] } }>(page, 'updateBot', { id: botId })).bot

/** The modes the agent switched the thread on task `title` to, as `mode:inTurn`. */
function threadModes(botId: string, title: string) {
  const lines = (file: string) => existsSync(join(workspace(botId), file))
    ? readFileSync(join(workspace(botId), file), 'utf8').split('\n').filter(Boolean).map((l) => JSON.parse(l))
    : []
  const session = lines('prompts.jsonl').find((p) => p.text.includes('<task_brief ') && p.text.includes(`"${title}"`))?.session
  if (!session) return []
  return lines('modes.jsonl').filter((m) => m.session === session).map((m) => `${m.mode}:${m.inTurn}`)
}

async function addWork(page: Page, botId: string, title: string, brief: string) {
  await api(page, 'send', { botId, text: `ADD ${title}|${brief}` })
  await expect.poll(async () => (await work(page, botId)).work.some((t) => t.title === title)).toBe(true)
}

test("a bot's Permissions reach its task threads, also while they work", async () => {
  const { browser, page } = await attach()
  const name = `Thread approvals e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: `${fixtureCommand(workAgent)} modes`, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'updateBot', { id: botId, maxThreads: 2, mode: 'bypassPermissions' })
    await page.locator('.roster-row', { hasText: name }).click()

    // Set to Bypass permissions before the task: its thread opens in it and runs its command without a card.
    await addWork(page, botId, 'Quiet', 'PERMISSION')
    await expect(page.locator('.transcript')).toContainText('Report Quiet')
    expect(threadModes(botId, 'Quiet')).toEqual(['bypassPermissions:false'])
    expect((await work(page, botId)).work.find((t) => t.title === 'Quiet')?.result ?? '').toMatch(/bypassed$/)
    await expect(page.locator('.permission-card')).toHaveCount(0)

    // Switched back to asking while the next thread works: that thread switches there and then, and asks.
    await addWork(page, botId, 'Asks', 'PERMISSION:asks')
    await expect.poll(() => threadModes(botId!, 'Asks')).toEqual(['bypassPermissions:false'])
    await api(page, 'updateBot', { id: botId, mode: 'default' })
    await expect.poll(() => threadModes(botId!, 'Asks')).toEqual(['bypassPermissions:false', 'default:true'])
    writeFileSync(join(workspace(botId), 'release-asks'), '')
    const card = page.locator('.permission-card', { hasText: 'Work · Asks' })
    await expect(card).toBeVisible()
    await card.getByRole('button', { name: 'Allow', exact: true }).click()
    await expect(page.locator('.transcript')).toContainText('Report Asks')

    // And to Bypass permissions while one works: it switches mid-turn and asks nothing.
    await addWork(page, botId, 'Bypassed', 'PERMISSION:bypassed')
    await expect.poll(() => threadModes(botId!, 'Bypassed')).toEqual(['default:false'])
    await api(page, 'updateBot', { id: botId, mode: 'bypassPermissions' })
    await expect.poll(() => threadModes(botId!, 'Bypassed')).toEqual(['default:false', 'bypassPermissions:true'])
    writeFileSync(join(workspace(botId), 'release-bypassed'), '')
    await expect(page.locator('.transcript')).toContainText('Report Bypassed')
    await expect(page.locator('.permission-card', { hasText: 'Work · Bypassed' })).toHaveCount(0)
  } finally {
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
