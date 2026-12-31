import { test, expect, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, appPage, attach, echoBot, openPage, typeMessage } from './sandbox.ts'

// The host decides which cards wait on the user (docs/design/notification-dots.md, "Cards that wait on you"): a
// choice card and a login request keep their bot's amber dot after the turn ends, until answered or cancelled. An
// answer starts a turn whose reply would leave the white unread dot if it landed after the chat was left, so each
// answer's reply is read in the open chat before leaving it (#1270).
const fixtures = join(resolve(__dirname, '../../..'), 'host/tests/fixtures')

type Entry = { id: string; kind: string; data: { decision?: boolean; status?: string; connectionRequest?: { status?: string } } }

const history = async (page: Page, botId: string) => (await api<{ entries: Entry[] }>(page, 'history', { botId })).entries

async function bot(page: Page, name: string, fixture: string) {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: fixtureCommand(join(fixtures, fixture)), connectors: [], skills: [], notify: false,
  })
  return bot.id
}

test('a choice card keeps its bot amber after the turn until a press or a typed message answers it', async () => {
  const { browser, page } = await attach()
  const ids: string[] = []
  try {
    const name = `Choice wait e2e ${Date.now()}`
    const other = `Elsewhere e2e ${Date.now()}`
    ids.push(await bot(page, name, 'team_agent.py'), (await echoBot(page, other)).id)
    const botId = ids[0]!
    const row = page.locator('.roster-row', { hasText: name })
    const dot = row.locator('[data-dot]')
    const amber = row.locator('[data-dot="needsYou"]')
    const elsewhere = () => page.locator('.roster-row', { hasText: other }).click()
    const replies = page.locator('.transcript .message.agent', { hasText: 'reply:' })

    // Asked while another chat is open: the turn ends, the card still waits, so the row is amber.
    await elsewhere()
    await api(page, 'send', { botId, text: 'ASK Which way?|Left|Right' })
    await expect.poll(async () => (await history(page, botId)).find((e) => e.data.decision)?.data.status).toBe('pending')
    await expect(dot).toHaveAttribute('data-dot', 'needsYou')

    // Answered with a press, the dot goes.
    await row.click()
    const card = page.locator('.decision-card').last()
    await card.getByRole('button', { name: 'Left', exact: true }).click()
    await expect(card.locator('button.decision-option')).toHaveCount(0)
    await expect(replies).toHaveCount(1, { timeout: 20_000 })
    await elsewhere()
    await expect(amber).toHaveCount(0)
    await expect(dot).toHaveCount(0)

    // Asked again, answered by a message typed in the chat's box: the dot goes too.
    await api(page, 'send', { botId, text: 'ASK Which colour?|Red|Blue' })
    await expect(dot).toHaveAttribute('data-dot', 'needsYou')
    await row.click()
    await expect(page.locator('.decision-card').last().locator('button.decision-option')).toHaveCount(2)
    await typeMessage(page, 'Green please')
    await expect.poll(async () => (await history(page, botId)).filter((e) => e.data.decision).at(-1)?.data.status).toBe('answered')
    await expect(replies).toHaveCount(2, { timeout: 20_000 })
    await elsewhere()
    await expect(amber).toHaveCount(0)
    await expect(dot).toHaveCount(0)
  } finally {
    for (const botId of ids) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a login request keeps its bot amber until it is cancelled', async () => {
  const { browser, page } = await attach()
  const ids: string[] = []
  try {
    const name = `Login wait e2e ${Date.now()}`
    const other = `Elsewhere e2e ${Date.now()}`
    ids.push(await bot(page, name, 'connection_request_agent.py'), (await echoBot(page, other)).id)
    const botId = ids[0]!
    const dot = page.locator('.roster-row', { hasText: name }).locator('[data-dot]')

    await page.locator('.roster-row', { hasText: other }).click()
    await api(page, 'send', { botId, text: 'LOGIN github.com' })
    const request = async () => (await history(page, botId)).find((e) => e.data.connectionRequest)
    await expect.poll(async () => (await request())?.data.connectionRequest?.status).toBe('pending')
    await expect(dot).toHaveAttribute('data-dot', 'needsYou')

    // Its card offers Save; cancelled, it stops waiting and the dot goes.
    await page.locator('.roster-row', { hasText: name }).click()
    await expect(page.locator('.request-card', { hasText: 'github.com' }).getByRole('button', { name: 'Save' })).toBeVisible()
    await api(page, 'connectorRequestFinish', { entryId: (await request())!.id, cancel: true })
    await expect(page.locator('.request-card', { hasText: 'github.com' })).toContainText('Cancelled')
    await page.locator('.roster-row', { hasText: other }).click()
    await expect(dot).toHaveCount(0)
  } finally {
    for (const botId of ids) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// Nothing on a card can work once its connector is gone, so it kept its bot amber for up to a day (#1114).
test('removing a connector cancels the request that waits for it, and leaves another connector’s waiting', async () => {
  const { browser, page } = await attach()
  const asked: { name: string; botId: string; connector: string }[] = []
  try {
    for (const which of ['Removed', 'Kept']) {
      const name = `${which} connector e2e ${Date.now()}`
      const { connector } = await api<{ connector: { id: string } }>(page, 'installConnector', {
        name, command: fixtureCommand(join(fixtures, 'credential_mcp.py')), env: {}, headers: {},
      })
      asked.push({ name, connector: connector.id, botId: await bot(page, name, 'connection_request_agent.py') })
    }
    const [removed, kept] = asked as [(typeof asked)[0], (typeof asked)[0]]
    const amber = (name: string) => page.locator('.roster-row', { hasText: name }).locator('[data-dot="needsYou"]')
    const status = async (botId: string) => (await history(page, botId)).find((e) => e.data.connectionRequest)?.data.connectionRequest?.status
    const card = (name: string) => page.locator('.request-card', { hasText: name })
    for (const { name, botId, connector } of asked) {
      await api(page, 'send', { botId, text: `SECRET ${connector}` })
      await expect.poll(() => status(botId)).toBe('pending')
      await expect(amber(name)).toHaveCount(1)
    }
    await page.locator('.roster-row', { hasText: removed.name }).click()
    await expect(card(removed.name).getByRole('button', { name: 'Connect' })).toBeVisible()

    await openPage(page, 'Marketplace')
    await appPage(page).locator('.market-installed').click()
    await page.getByRole('button', { name: `Remove ${removed.name}` }).click()
    await page.getByRole('button', { name: 'Remove', exact: true }).last().click()
    await expect(page.getByRole('button', { name: `Remove ${removed.name}` })).toHaveCount(0)

    await openPage(page, 'Bots')
    await expect(amber(kept.name)).toHaveCount(1)
    await expect(amber(removed.name)).toHaveCount(0)
    await page.locator('.roster-row', { hasText: removed.name }).click()
    await expect(card(removed.name)).toContainText('Cancelled')
    await expect(card(removed.name).getByRole('button')).toHaveCount(0)
    await page.locator('.roster-row', { hasText: kept.name }).click()
    await expect(card(kept.name).getByRole('button', { name: 'Connect' })).toBeVisible()
    expect(await status(kept.botId)).toBe('pending')
  } finally {
    for (const { botId, connector } of asked) {
      await api(page, 'deleteBot', { botId }).catch(() => {})
      await api(page, 'removeConnector', { id: connector }).catch(() => {})
    }
    await page.reload().catch(() => {}) // Leaves Marketplace, which would cover what the next spec clicks.
    await browser.close()
  }
})
