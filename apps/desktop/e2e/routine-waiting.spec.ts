import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { test, expect } from '@playwright/test'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, sandbox, setPref, typeMessage } from './sandbox.ts'

// A scripted agent that answers ACP's auth-required (-32000) to a prompt saying SIGNED_OUT until a `signed-in` file is in
// its folder (host/tests/fixtures/routine_agent.py). Playwright loads specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/routine_agent.py')

type Listing = { routines: { id: string; needsSetup?: { setup: string } | null }[]; runs: { routineId: string; status: string }[] }

test("a routine whose agent needs a sign-in waits for it, says so once, and runs again once a turn goes through", async () => {
  const { browser, page } = await attach()
  const name = `Routine waiting e2e ${Date.now()}`
  let botId: string | undefined
  try {
    await setPref(page, 'appLanguage', 'en')
    await page.reload()
    // As Codex, an agent Codync signs in to.
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'codex', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', {
      botId, name: 'Morning report', instruction: 'SIGNED_OUT', triggers: [{ type: 'webhook' }], timeoutSeconds: 30,
    })
    const listing = () => api<Listing>(page, 'routines', { botId })
    const failed = async () => (await listing()).runs.filter((r) => r.status === 'failed').length
    await api(page, 'runRoutine', { botId, id: routine.id })
    await expect.poll(failed, { timeout: 30_000 }).toBe(1)

    await page.locator('.roster-row', { hasText: name }).click()
    const notice = page.locator('.transcript').getByText(/^Routine paused: Codex needs you to sign in/)
    await expect(notice).toHaveCount(1)
    await openDetails(page, 'Details')
    const row = page.locator('.routines-card', { hasText: 'Morning report' }).locator('.routine-row')
    await expect(row).toContainText('Waiting for Codex sign-in')

    // A webhook delivery while it waits still runs its own event, and fails the same way without telling again
    // (running it by hand would end the wait and tell anew).
    const hook = await api<{ localUrl: string; key: string }>(page, 'routineWebhook', { botId, id: routine.id })
    const delivered = await fetch(hook.localUrl, {
      method: 'POST', headers: { authorization: `Bearer ${hook.key}`, 'content-type': 'application/json' }, body: JSON.stringify({ text: 'second' }),
    })
    expect(delivered.ok).toBe(true)
    await expect.poll(failed, { timeout: 30_000 }).toBe(2)
    expect((await listing()).runs.some((r) => r.status === 'pending')).toBe(false)
    await expect(row).toContainText('Waiting for Codex sign-in')
    await expect(notice).toHaveCount(1)

    // Signed in: the bot's next turn goes through, and the routine stops waiting.
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'signed-in'), '')
    await typeMessage(page, 'hello')
    await expect(row).not.toContainText('Waiting for Codex', { timeout: 20_000 })
    expect((await listing()).routines.find((r) => r.id === routine.id)?.needsSetup ?? null).toBeNull()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})
