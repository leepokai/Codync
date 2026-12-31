import { test, expect, type Page } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { agent, signedOutBot } from './fallback-bot.ts'
import { api, attach, openDetails, sandbox, typeMessage } from './sandbox.ts'

type Bot = { id: string; resting?: { reason: string; model?: string | null }[] }
type Entry = { data: { connectionRequest?: { kind?: string } } }

const signInCards = async (page: Page, botId: string) =>
  (await api<{ entries: Entry[] }>(page, 'history', { botId })).entries.filter((e) => e.data.connectionRequest?.kind === 'agent').length

// #840: OpenCode answers any provider's refused key as ACP's auth-required error. The turn moves on, nothing asks to
// sign in to OpenCode, and a bot on another of its providers still answers from it.
test("a provider's refusal moves the turn on without signing OpenCode out", async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const bots: string[] = []
  // Models of this run's own: the last run's refused one may still rest.
  const openCode = async (name: string, model: string) => {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name, backend: 'opencode', command: agent('primary'), model, connectors: [], skills: [], notify: false,
      fallbacks: [{ backend: 'codex', command: agent('standin'), model: null, modelOptions: {} }],
    })
    bots.push(bot.id)
    return bot.id
  }
  const chat = page.getByRole('log', { name: 'Messages' })
  try {
    const refused = await openCode(`Provider refused e2e ${stamp}`, `gateway/glm-${stamp}`)
    await openCode(`Other provider e2e ${stamp}`, `other/mini-${stamp}`)
    const asks = { code: -32000, message: 'Authentication required: provider authentication required' }
    writeFileSync(join(sandbox().home, 'bots', refused, 'workspace', 'primary.error.json'), JSON.stringify(asks))

    await page.locator('.roster-row', { hasText: `Provider refused e2e ${stamp}` }).click()
    await typeMessage(page, 'Hello')
    await expect(chat.locator('.switch-divider').filter({ hasText: /OpenCode.*Codex.*Provider refused/ })).toBeVisible({ timeout: 30_000 })
    await expect(chat.getByText('standin answered')).toBeVisible({ timeout: 30_000 })
    await expect(chat.locator('.request-card')).toHaveCount(0)
    expect(await signInCards(page, refused)).toBe(0)
    await page.locator('.composer-dock .thread-option[title="Model"]').click()
    await expect(page.locator('.model-picker-status')).toHaveText(/^Provider refused\s*Switch back$/)
    await page.keyboard.press('Escape')
    const { bot } = await api<{ bot: Bot }>(page, 'updateBot', { id: refused })
    // Only models rest, not the login; an earlier run's may still be listed.
    expect(bot.resting).toContainEqual(expect.objectContaining({ model: `gateway/glm-${stamp}`, reason: 'providerAuth' }))
    expect(bot.resting?.filter((r) => !r.model)).toEqual([])
    const panel = await openDetails(page, 'Settings')
    await expect(panel.getByText(/^Using Codex /)).toHaveText("Using Codex while OpenCode can't answer")
    await page.screenshot({ path: 'test-results/fallback-provider-refused.png' })

    await page.locator('.roster-row', { hasText: `Other provider e2e ${stamp}` }).click()
    await typeMessage(page, 'Hello')
    await expect(chat.getByText('primary answered')).toBeVisible({ timeout: 30_000 })
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// The other side of #840: an agent that is signed out itself still asks to sign in.
test('a signed-out agent still gets its sign-in card', async () => {
  const { browser, page } = await attach()
  const name = `Signed out card e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const id = botId = await signedOutBot(page, name)
    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    await expect(chat.locator('.switch-divider').filter({ hasText: /Kimi Code.*Codex.*Signed out/ })).toBeVisible()
    await expect(chat.locator('.request-card').first()).toBeVisible()
    expect(await signInCards(page, id)).toBe(1)
    await page.screenshot({ path: 'test-results/fallback-signed-out-card.png' })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// #1690: OpenCode's Claude Agent runs the user's own Claude Code, which a sign-in to OpenCode doesn't sign in. The chat
// keeps the words that say what does, a bot with a fallback goes on to it, and OpenCode's other bots still answer.
test('Claude Code signed out inside OpenCode says what to run, and asks for no sign-in to OpenCode', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const bots: string[] = []
  const openCode = async (name: string, model: string, fallbacks: object[] = []) => {
    const { bot } = await api<{ bot: Bot }>(page, 'createBot', {
      name: `${name} e2e ${stamp}`, backend: 'opencode', command: agent('primary'), model: `${model}-${stamp}`,
      connectors: [], skills: [], notify: false, fallbacks,
    })
    bots.push(bot.id)
    return bot.id
  }
  const chat = page.getByRole('log', { name: 'Messages' })
  const say = async (name: string) => {
    await page.locator('.roster-row', { hasText: `${name} e2e ${stamp}` }).click()
    await typeMessage(page, 'Hello')
  }
  try {
    const alone = await openCode('Claude Agent alone', 'claude-agent/opus')
    const moved = await openCode('Claude Agent moved on', 'claude-agent/sonnet', [{ backend: 'codex', command: agent('standin'), model: null, modelOptions: {} }])
    await openCode('Beside Claude Agent', 'other/mini')
    const signedOut = {
      code: -32603, message: 'Internal error: Claude Code is not logged in. Run `claude auth login` in a terminal.',
      data: { service: 'session', errorName: 'provider.unknown' },
    }
    for (const id of [alone, moved]) writeFileSync(join(sandbox().home, 'bots', id, 'workspace', 'primary.error.json'), JSON.stringify(signedOut))

    await say('Claude Agent alone')
    await expect(chat.getByText('Claude Code is not logged in. Run `claude auth login` in a terminal.')).toBeVisible({ timeout: 30_000 })
    await page.screenshot({ path: 'test-results/claude-agent-signed-out.png' })
    await expect(chat.locator('.request-card')).toHaveCount(0)
    // Its login in the model panel says why a model there can't answer (the first to be tried again: maybe an earlier
    // test's), not a time as at a usage limit.
    await page.locator('.composer-dock .thread-option[title="Model"]').click()
    await expect(page.locator('.model-picker-agent[aria-pressed="true"]')).toHaveAttribute('title', /^OpenCode.* · Provider refused$/)
    await page.keyboard.press('Escape')

    await say('Claude Agent moved on')
    await expect(chat.locator('.switch-divider').filter({ hasText: /OpenCode.*Codex.*Provider refused/ })).toBeVisible({ timeout: 30_000 })
    await expect(chat.getByText('standin answered')).toBeVisible({ timeout: 30_000 })
    await expect(chat.locator('.request-card')).toHaveCount(0)
    await page.screenshot({ path: 'test-results/claude-agent-moved-on.png' })
    for (const id of [alone, moved]) expect(await signInCards(page, id)).toBe(0)
    const { bot } = await api<{ bot: Bot }>(page, 'updateBot', { id: moved })
    expect(bot.resting?.filter((r) => !r.model)).toEqual([])

    await say('Beside Claude Agent')
    await expect(chat.getByText('primary answered')).toBeVisible({ timeout: 30_000 })
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
