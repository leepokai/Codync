import { expect, test, type Page } from '@playwright/test'
import { resolve } from 'node:path'
import { localBots } from './app-model.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, withPrefs } from './sandbox.ts'

const agent = resolve(__dirname, '../../../host/tests/fixtures/send_cli_agent.py')

// When the Island is already enabled, CDP may list its window before the chat window.
async function attachChat() {
  const { browser, page } = await attach()
  const chat = page.context().pages().find((p) => new URL(p.url()).searchParams.get('window') === 'chat')
  if (!chat) throw new Error('The sandbox chat window is missing.')
  return { browser, page: chat }
}

const hasBot = (island: Page, botId: string) => island.evaluate(async (botId) => {
  const { summary } = await window.codync.island.state()
  return summary.bots.some((bot) => bot.ref.endsWith('/' + botId))
}, botId)

test('showing a hidden bot again does not replay its last completion', async () => {
  const { browser, page } = await attachChat()
  const name = `Island notice ${Date.now()}`
  const wasEnabled = await page.evaluate(() => window.codync.island.enabled())
  const restoreLanguage = await withPrefs(page, { appLanguage: 'en' })
  let botId: string | undefined
  try {
    test.skip(!(await page.evaluate(() => window.codync.island.supported)), 'This platform has no island window.')
    await page.evaluate(() => window.codync.island.setEnabled(true))
    const islandPage = () => page.context().pages().find((p) => p.url().includes('?window=island'))
    await expect.poll(islandPage).toBeTruthy()
    const island = islandPage()!
    const panel = island.locator('.island')
    const closedMode = /^(hidden|peek|compact)$/
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await expect.poll(() => hasBot(island, bot.id)).toBe(true)

    // A hidden Island can have zero height, so open it and wait for the shared header.
    await island.getByRole('button', { name: 'Show bots', exact: true }).dispatchEvent('click')
    await expect(panel.locator('.island-header').getByRole('button', { name: 'Bots', exact: true })).toBeVisible()
    await panel.getByRole('button', { name: 'Open Codync', exact: true }).click()
    await expect(panel).toHaveAttribute('data-mode', closedMode)

    const hideAndShow = async () => {
      await api(page, 'updateBot', { id: bot.id, hidden: true })
      await expect.poll(() => hasBot(island, bot.id)).toBe(false)
      await expect(panel).toHaveAttribute('data-mode', closedMode, { timeout: 1000 })
      await api(page, 'updateBot', { id: bot.id, hidden: false })
      await expect.poll(() => hasBot(island, bot.id)).toBe(true)
      await island.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))))
      await expect(panel).toHaveAttribute('data-mode', closedMode, { timeout: 1000 })
    }

    await api(page, 'send', { botId, text: 'CLI_MODE=echo CLI_TEXT=First island reply' })
    await expect(panel).toHaveAttribute('data-mode', 'finished')
    await expect(island.locator('.island-alert')).toContainText('First island reply')
    await island.getByRole('button', { name: 'OK', exact: true }).click()
    await expect(panel).toHaveAttribute('data-mode', closedMode)
    await hideAndShow()

    await api(page, 'send', { botId, text: 'CLI_MODE=echo CLI_TEXT=Second island reply' })
    await expect(panel).toHaveAttribute('data-mode', 'finished')
    await expect(island.locator('.island-alert')).toContainText('Second island reply')
    await hideAndShow()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate((on) => window.codync.island.setEnabled(on), wasEnabled)
    await restoreLanguage()
    await browser.close()
  }
})

test('two replies from the same bot before one Island update each get a banner', async () => {
  const { browser, page } = await attachChat()
  const wasEnabled = await page.evaluate(() => window.codync.island.enabled())
  const restoreLanguage = await withPrefs(page, { appLanguage: 'en' })
  let botId: string | undefined
  try {
    test.skip(!(await page.evaluate(() => window.codync.island.supported)), 'This platform has no island window.')
    await page.evaluate(() => window.codync.island.setEnabled(true))
    const islandPage = () => page.context().pages().find((p) => p.url().includes('?window=island'))
    await expect.poll(islandPage).toBeTruthy()
    const island = islandPage()!
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: `Rapid replies ${Date.now()}`, backend: 'custom', command: fixtureCommand(agent), notify: false,
    })
    botId = bot.id
    await expect.poll(() => hasBot(island, bot.id)).toBe(true)

    // The host runs normally; both of its turns finish before the renderer's 150 ms summary timer fires.
    await page.clock.pauseAt(new Date(Date.now() + 1000))
    const completion = async () => {
      const { bot } = await api<{ bot: { completionReplyId?: string } }>(page, 'getBot', { botId })
      return bot.completionReplyId
    }
    let previous: string | undefined
    for (const text of ['First rapid reply', 'Second rapid reply']) {
      await api(page, 'send', { botId, text: `CLI_MODE=echo CLI_TEXT=${text}` })
      await expect.poll(async () => {
        const id = await completion()
        return Boolean(id && id !== previous)
      }).toBe(true)
      previous = await completion()
    }
    await localBots(page)
    const batch = island.evaluate((id) => new Promise<string[]>((resolve) => {
      const stop = window.codync.island.onSummary(({ bots }) => {
        const replies = bots.find((bot) => bot.ref.endsWith('/' + id))?.completions
        if (!replies?.length) return
        stop()
        resolve(replies.map((reply) => reply.text))
      })
    }), bot.id)
    await page.clock.resume()
    expect(await batch).toEqual(['First rapid reply', 'Second rapid reply'])
    const banner = island.locator('.island-content:not(.leaving) .island-alert')
    for (const text of ['Second rapid reply', 'First rapid reply']) {
      await expect(banner).toContainText(text)
      await banner.getByRole('button', { name: 'OK', exact: true }).click()
    }
    await expect(island.locator('.island')).not.toHaveAttribute('data-mode', 'finished')
  } finally {
    await page.clock.resume()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.evaluate((on) => window.codync.island.setEnabled(on), wasEnabled)
    await restoreLanguage()
    await browser.close()
  }
})

test('a failed room turn opens the room from the member’s island notice', async () => {
  const { browser, page } = await attachChat()
  const wasEnabled = await page.evaluate(() => window.codync.island.enabled())
  const restoreLanguage = await withPrefs(page, { appLanguage: 'en' })
  const ids: string[] = []
  try {
    test.skip(!(await page.evaluate(() => window.codync.island.supported)), 'This platform has no island window.')
    await page.evaluate(() => window.codync.island.setEnabled(true))
    const islandPage = () => page.context().pages().find((p) => p.url().includes('?window=island'))
    await expect.poll(islandPage).toBeTruthy()
    const island = islandPage()!
    const memberName = `Member ${Date.now()}`
    const roomName = `Room for ${memberName}`
    const create = async (body: Record<string, unknown>) => {
      const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', body)
      ids.push(bot.id)
      return bot.id
    }
    const member = await create({ name: memberName, backend: 'custom', command: fixtureCommand(agent), notify: false })
    const room = await create({ name: roomName, kind: 'group', members: [member], notify: false })
    await expect.poll(() => hasBot(island, member)).toBe(true)

    await api(page, 'send', { botId: room, text: 'CLI_MODE=error' })
    const banner = island.locator('.island-content:not(.leaving) .island-alert')
    await expect(banner).toContainText(memberName)
    await expect(banner).toContainText('fixture failure')
    await banner.getByText('Open conversation', { exact: true }).click()
    await expect(page.locator('.roster-row.selected')).toContainText(roomName)

    // Both events in one bridge update, independent of the host's and renderer's scheduling.
    const sendPair = (newest: 'room' | 'direct') => page.evaluate(async ({ member, room, newest }) => {
      const { summary } = await window.codync.island.state()
      const bot = summary.bots.find((b) => b.ref.endsWith('/' + member))!
      const roomRef = bot.ref.slice(0, -member.length) + room
      const pair = {
        ...bot, completions: [{ id: 'reply-' + newest, rev: newest === 'direct' ? 12 : 10, text: 'Direct reply ' + newest }],
        roomFailures: [{ id: 'error-' + newest, rev: 11, roomRef, text: 'Room error ' + newest }],
      }
      window.codync.island.setSummary({ ...summary, bots: summary.bots.map((b) => b === bot ? pair : b) })
    }, { member, room, newest })
    for (const newest of ['direct', 'room'] as const) {
      await sendPair(newest)
      await expect(banner).toContainText((newest === 'direct' ? 'Direct reply ' : 'Room error ') + newest)
      await banner.getByRole('button', { name: 'OK', exact: true }).click()
      await expect(banner).toContainText((newest === 'room' ? 'Direct reply ' : 'Room error ') + newest)
      await banner.getByRole('button', { name: 'OK', exact: true }).click()
      await expect(island.locator('.island')).not.toHaveAttribute('data-mode', /^(failed|finished)$/)
    }

    for (const removal of ['hide member', 'delete room', 'delete member']) {
      const group = removal === 'delete member' ? await create({ name: 'Another room', kind: 'group', members: [member] }) : room
      await api(page, 'send', { botId: group, text: 'CLI_MODE=error' })
      await expect(banner).toContainText('fixture failure')
      if (removal === 'hide member') await api(page, 'updateBot', { id: member, hidden: true })
      else await api(page, 'deleteBot', { botId: removal === 'delete room' ? group : member })
      await expect(island.locator('.island')).not.toHaveAttribute('data-mode', 'failed')
      await expect(banner.getByText('Open conversation', { exact: true })).toHaveCount(0)
      if (removal === 'hide member') {
        await api(page, 'updateBot', { id: member, hidden: false })
        await expect.poll(() => hasBot(island, member)).toBe(true)
      }
    }
  } finally {
    for (const id of ids.reverse()) await api(page, 'deleteBot', { botId: id }).catch(() => {})
    await page.evaluate((on) => window.codync.island.setEnabled(on), wasEnabled)
    await restoreLanguage()
    await browser.close()
  }
})
