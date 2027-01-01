import { test, expect, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openInstalled, openPage } from './sandbox.ts'

// A bot asks for an app such as Gmail, which Composio connects (docs/features/marketplace/apps.md).
const fixtures = join(resolve(__dirname, '../../..'), 'host/tests/fixtures')

type Connector = { id: string; registryName: string | null; url: string | null }

const connectors = async (page: Page) => (await api<{ items: Connector[] }>(page, 'connectors', {})).items

/** A bot whose agent asks with one of the request tools: `APP <toolkit>`, `SECRET <connectorId>`. */
async function askingBot(page: Page, name: string) {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: fixtureCommand(join(fixtures, 'connection_request_agent.py')), connectors: [], skills: [], notify: false,
  })
  return bot.id
}

const connectorPage = (page: Page) => page.locator('.modal-content', { has: page.locator('.connector-detail') })

// The reported bug (#1907): the card was for Gmail itself, which only a Composio key can connect, and no app has a field
// for that key any more. Whatever the user did, the card kept waiting.
test('a bot that asks for Gmail gets a card that opens the Composio connector', async () => {
  const { browser, page } = await attach()
  const name = `App request e2e ${Date.now()}`
  const composio = async () => (await connectors(page)).filter((c) => c.registryName === 'io.github.ComposioHQ/composio' || c.url?.includes('//connect.composio.dev/'))
  let botId: string | undefined
  try {
    for (const c of await composio()) await api(page, 'removeConnector', { id: c.id })
    botId = await askingBot(page, name)
    await api(page, 'send', { botId, text: 'APP gmail' })
    await page.locator('.roster-row', { hasText: name }).click()
    const card = page.locator('.request-card', { hasText: 'Composio' })
    await expect(card, "under the bot's own reason").toContainText('to test the card')
    await card.getByRole('button', { name: 'Connect', exact: true }).click()

    const sheet = connectorPage(page)
    await expect(sheet.getByRole('heading', { name: 'Composio', exact: true })).toBeVisible({ timeout: 30_000 })
    await expect(sheet.getByText('Not connected', { exact: true })).toBeVisible()
    // Not pressed: it would open Composio's sign-in in this computer's browser.
    await expect(sheet.getByRole('button', { name: 'Connect', exact: true })).toBeEnabled()
    expect(await composio(), 'opening it installed nothing').toEqual([])
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// An app connected with the old key is `composio-<app>`, and "Composio MCP" used to get such an id too: taken for an app,
// its card could not be completed, its page didn't open and it could not be removed.
test('a connector named after Composio completes its card, opens its page and can be removed', async () => {
  const { browser, page } = await attach()
  const name = `Composio e2e ${Date.now()}`
  const asker = `Asks for a key e2e ${Date.now()}`
  let id: string | undefined
  let botId: string | undefined
  try {
    id = (await api<{ connector: Connector }>(page, 'installConnector', {
      name, command: fixtureCommand(join(fixtures, 'credential_mcp.py')), env: {}, headers: {},
    })).connector.id
    expect(id, 'never an id of an app').not.toMatch(/^composio-/)
    botId = await askingBot(page, asker)
    await api(page, 'send', { botId, text: `SECRET ${id}` })
    await page.locator('.roster-row', { hasText: asker }).click()
    const card = page.locator('.request-card', { hasText: name })
    await card.getByPlaceholder('Credential or op:// reference').fill('test-private-key')
    await card.getByRole('button', { name: 'Connect', exact: true }).click()
    await expect(card.getByText('Connected', { exact: true })).toBeVisible({ timeout: 30_000 })

    await openPage(page, 'Extensions')
    await openInstalled(page)
    const row = page.locator('.market-row', { has: page.getByText(name, { exact: true }) })
    await row.click()
    const sheet = connectorPage(page)
    await expect(sheet.getByText('Connected', { exact: true })).toBeVisible({ timeout: 30_000 })
    await sheet.getByRole('button', { name: 'Remove', exact: true }).click()
    await page.getByRole('button', { name: 'Remove', exact: true }).last().click()
    await expect(row).toHaveCount(0)
    expect((await connectors(page)).map((c) => c.id)).not.toContain(id)
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (id) await api(page, 'removeConnector', { id }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await page.reload().catch(() => {}) // Leaves Extensions, which would cover what the next spec clicks.
    await browser.close()
  }
})

// The thread's work ended with the turn that asked, and its agent with it: Connect turned the connector on, then said
// "unknown bot", and the card kept waiting.
test('a card in a thread whose work ended is completed and the thread goes on', async () => {
  const { browser, page } = await attach()
  const name = `Key in a thread e2e ${Date.now()}`
  let id: string | undefined
  let botId: string | undefined
  try {
    id = (await api<{ connector: Connector }>(page, 'installConnector', {
      name, command: fixtureCommand(join(fixtures, 'credential_mcp.py')), env: {}, headers: {},
    })).connector.id
    botId = await askingBot(page, name)
    await api(page, 'startThread', { botId, text: `SECRET ${id}` })
    await openPage(page, 'Threads')
    await page.locator(`[data-thread-row="SECRET ${id}"][data-work-status="done"]`).click()
    const card = page.locator('.request-card', { hasText: name })
    await card.getByPlaceholder('Credential or op:// reference').fill('test-private-key')
    await card.getByRole('button', { name: 'Connect', exact: true }).click()
    await expect(card.getByText('Connected', { exact: true })).toBeVisible({ timeout: 30_000 })
    await expect(page.locator('.conversation').getByText('ok', { exact: true }), 'it goes on by itself').toBeVisible()
    const { bot } = await api<{ bot: { connectors: string[] } }>(page, 'updateBot', { id: botId })
    expect(bot.connectors, 'on for the bot').toContain(id)
  } finally {
    if (id) await api(page, 'removeConnector', { id }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})
