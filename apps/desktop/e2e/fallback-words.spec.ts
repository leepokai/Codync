import { test, expect, type Page } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { agent } from './fallback-bot.ts'
import { api, attach, openDetails, rosterRow, sandbox, typeMessage } from './sandbox.ts'

// #1793: many agents only pass on what their model's provider said, and name no kind of error. Codync reads those words:
// a used-up quota moves the bot on to its next agent, and words that blame no provider leave it where it is
// (docs/features/agent-fallback/error-words.md).

type Bot = { id: string; agentStep?: unknown; resting?: { reason: string }[] }

/** Says "Hello" to a new bot whose own agent, `backend`, answers with an error that holds `words` alone, and who has a
 * Codex fallback. Both are played by the scripted agent, under a command of this test's own: an agent that rests does so
 * for every bot on it. `check` gets the bot as the host has it. */
async function failsWith(backend: string, words: string, check: (page: Page, bot: () => Promise<Bot>) => Promise<void>) {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const name = `Error words e2e ${stamp}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name, backend, command: `${agent('primary')} ${stamp}`, connectors: [], skills: [], notify: false,
      fallbacks: [{ backend: 'codex', command: `${agent('standin')} ${stamp}`, model: null, modelOptions: {} }],
    })
    const id = botId = bot.id
    writeFileSync(join(sandbox().home, 'bots', id, 'workspace', 'primary.error.json'), JSON.stringify({ code: -32603, message: words }))
    await rosterRow(page, name).click()
    await typeMessage(page, 'Hello')
    await check(page, async () => (await api<{ bot: Bot }>(page, 'updateBot', { id })).bot)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
}

test("a provider's words alone move the bot on, and the chat and its settings say why", async () => {
  await failsWith('kimi', 'You exceeded your current quota, please check your plan and billing details.', async (page, bot) => {
    const chat = page.getByRole('log', { name: 'Messages' })
    await expect(chat.getByText('standin answered')).toBeVisible({ timeout: 30_000 })
    await expect(chat.locator('.switch-divider')).toHaveText(/Kimi Code.*Codex.*Usage limit · Resets/)
    expect((await bot()).resting?.map((r) => r.reason)).toEqual(['usageLimit'])
    const panel = await openDetails(page, 'Settings')
    await expect(panel.getByText(/^Using Codex: Kimi Code reached its usage limit, resets/)).toBeVisible()
    await page.screenshot({ path: 'test-results/fallback-words-moved-on.png' })
  })
})

test('words that blame no provider keep the bot on its agent, and its chat shows them', async () => {
  await failsWith('qwen', "The answer couldn't be read", async (page, bot) => {
    const chat = page.getByRole('log', { name: 'Messages' })
    await expect(chat.getByText("The answer couldn't be read")).toBeVisible({ timeout: 30_000 })
    await expect(chat.locator('.switch-divider')).toHaveCount(0)
    await expect(chat.getByText('standin answered')).toHaveCount(0)
    const { agentStep, resting } = await bot()
    expect({ agentStep: agentStep ?? null, resting: resting ?? [] }, 'it stays on its own agent, which rests for nothing').toEqual({ agentStep: null, resting: [] })
    await page.screenshot({ path: 'test-results/fallback-words-stayed.png' })
  })
})
