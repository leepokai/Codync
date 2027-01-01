import { test, expect, type Page } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { agent } from './fallback-bot.ts'
import { api, attach, openDetails, rosterRow, sandbox, typeMessage } from './sandbox.ts'

// #1793: many agents only pass on what their model's provider said, and name no kind of error. Codync reads those words:
// a used-up quota moves the bot on to its next agent, and words that blame no provider leave it where it is
// (docs/features/agent-fallback/error-words.md).

type Bot = { id: string; agentStep?: unknown; resting?: { reason: string; model?: string | null }[] }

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

// OpenRouter's words where some credit is left, only too little for the tokens an agent asks for each time.
const TOO_DEAR = 'This request requires more credits, or fewer max_tokens. You requested up to 32000 tokens, but can only afford 1200.'

test('a model too dear for the credit left rests alone: the login goes on with a cheaper one, for every bot', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const on = (model: string) => ({ backend: 'kimi', command: `${agent('primary')} ${stamp}`, model, modelOptions: {} })
  const codex = { backend: 'codex', command: `${agent('standin')} ${stamp}`, model: null, modelOptions: {} }
  const bots: string[] = []
  const add = async (name: string, model: string, fallbacks: object[]) => {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', { name, ...on(model), connectors: [], skills: [], notify: false, fallbacks })
    bots.push(bot.id)
    return bot.id
  }
  const [dear, cheap] = [`Dear model e2e ${stamp}`, `Cheap model e2e ${stamp}`]
  const chat = page.getByRole('log', { name: 'Messages' })
  const sayHello = async (name: string) => {
    await rosterRow(page, name).click()
    await typeMessage(page, 'Hello')
    await expect(chat.getByText('primary answered')).toBeVisible({ timeout: 30_000 })
    await expect(chat.getByText('standin answered')).toHaveCount(0)
  }
  try {
    const id = await add(dear, 'big', [on('small'), codex])
    await add(cheap, 'small', [codex])
    writeFileSync(join(sandbox().home, 'bots', id, 'workspace', 'primary.error_once.json'), JSON.stringify({ code: -32603, message: TOO_DEAR }))

    await sayHello(dear)
    await expect(chat.locator('.switch-divider')).toHaveText(/Kimi Code · big.*Kimi Code · small.*Out of credits/)
    const { bot } = await api<{ bot: Bot }>(page, 'updateBot', { id })
    expect(bot.resting?.map((r) => [r.model, r.reason])).toEqual([['big', 'outOfCredits']])
    const panel = await openDetails(page, 'Settings')
    await expect(panel.getByText('Using Kimi Code · small while Kimi Code · big is out of credits')).toBeVisible()
    await page.screenshot({ path: 'test-results/fallback-words-too-dear.png' })

    await sayHello(cheap)
    await expect(chat.locator('.switch-divider')).toHaveCount(0)
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
