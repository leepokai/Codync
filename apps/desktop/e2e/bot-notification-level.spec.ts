import { test, expect, type Page } from '@playwright/test'
import { api, attach, hostAuth, openDetails, openPage, rosterRow, sandbox, standInAgent } from './sandbox.ts'

type Bot = { notificationLevel?: string | null }

// A bot's own level overrides each device's; the host keeps it, and Follow device clears it again.
test("a bot's Notification level row saves its own level and goes back to following the device", async () => {
  const { browser, page } = await attach()
  const name = `Level e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command: 'true', connectors: [], skills: [], notify: true })
    botId = bot.id
    const level = async () => (await api<{ bot: Bot }>(page, 'updateBot', { id: bot.id })).bot.notificationLevel ?? null

    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Settings')
    const row = details.locator('.card-row', { hasText: 'Notification level' })
    await row.scrollIntoViewIfNeeded()
    const choose = async (from: string, to: string) => {
      await row.locator(`.choice-picker[title="${from}"]`).click()
      await page.getByRole('menuitemradio', { name: new RegExp(`^${to}`) }).click()
      await expect(row.locator(`.choice-picker[title="${to}"]`)).toBeVisible()
    }

    await choose('Follow device', 'Important')
    await expect.poll(level).toBe('important')
    await choose('Important', 'Follow device')
    await expect.poll(level).toBe(null)
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

type Alert = { botId: string; threadId?: string; kind: string; rings: string[] }

/** The live `alert` events of the sandbox host from when `ready` resolves, until `stop` aborts the stream. */
function liveAlerts(page: Page, stop: AbortSignal) {
  const seen: Alert[] = []
  let connected = () => {}
  const ready = new Promise<void>((resolve) => { connected = resolve })
  const done = (async () => {
    const { rev } = await api<{ rev: number }>(page, 'hello', {})
    const res = await fetch(`http://127.0.0.1:${sandbox().port}/events?since=${rev}`, { headers: hostAuth(), signal: stop })
    connected()
    const decoder = new TextDecoder()
    let text = ''
    for await (const chunk of res.body ?? []) {
      text += decoder.decode(chunk as Uint8Array, { stream: true })
      const lines = text.split('\n')
      text = lines.pop() ?? ''
      for (const line of lines.filter((l) => l.startsWith('data: '))) {
        const event = JSON.parse(line.slice(6)) as { type: string; alert?: Alert }
        if (event.type === 'alert' && event.alert) seen.push(event.alert)
      }
    }
  })().catch((error: unknown) => { if (!stop.aborted) throw error })
  return { seen, ready, done }
}

// At Important, a thread's finished reply waits in the thread and arrives silently; the bot's reply in its chat sounds.
test("a thread's finished reply rings only All while a bot's chat reply rings Important too", async () => {
  const { browser, page } = await attach()
  const stop = new AbortController()
  const alerts = liveAlerts(page, stop.signal)
  let botId: string | undefined
  let thread: { botId: string; taskId: string } | undefined
  try {
    await standInAgent(page, 'devin')
    await alerts.ready // Alerts are live only: one sent before the stream is open never comes.
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name: `Rings e2e ${Date.now()}`, backend: 'devin', connectors: [], skills: [], notify: true })
    botId = bot.id
    await api(page, 'send', { botId, text: 'hello' })
    await expect.poll(() => alerts.seen.find((a) => a.botId === botId && !a.threadId)?.rings, { timeout: 20_000 }).toEqual(['all', 'important'])

    thread = await api<{ botId: string; taskId: string }>(page, 'startThread', { text: `Rings thread ${Date.now()}`, setup: { backend: 'devin' } })
    await expect.poll(() => alerts.seen.find((a) => a.threadId && a.kind === 'done' && a.botId === thread?.botId)?.rings, { timeout: 20_000 }).toEqual(['all'])
  } finally {
    stop.abort()
    await alerts.done
    if (thread) await api(page, 'dropWork', thread).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
