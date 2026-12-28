import { test, expect, type Page } from '@playwright/test'
import { createServer, type Server } from 'node:http'
import type { AddressInfo } from 'node:net'
import { api, appPage, attach, openPage } from './sandbox.ts'

type Connector = { id: string; name: string; needsReconnect?: boolean }

const GOOD_KEY = 'Bearer e2e-good-key'

/**
 * A remote MCP server (streamable HTTP, JSON replies) that answers only `Authorization: Bearer e2e-good-key` and
 * refuses anything else with 401, like a custom URL connector whose saved key was revoked. `oauth`: a server that
 * signs in instead, which nothing here completes.
 */
async function mcpServer(oauth = false) {
  const server: Server = createServer((req, res) => {
    const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`
    const send = (status: number, body: unknown) => res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(body))
    let raw = ''
    req.on('data', (chunk) => (raw += chunk))
    req.on('end', () => {
      const path = new URL(req.url ?? '/', base).pathname
      if (oauth && path === '/.well-known/oauth-authorization-server') {
        return send(200, { issuer: base, authorization_endpoint: `${base}/authorize`, token_endpoint: `${base}/token`, registration_endpoint: `${base}/register` })
      }
      if (path !== '/mcp') return send(404, {})
      if (oauth || req.headers.authorization !== GOOD_KEY) return res.writeHead(401, { 'www-authenticate': 'Bearer' }).end()
      if (req.method !== 'POST') return res.writeHead(405).end()
      const msg = JSON.parse(raw) as { id?: number; method: string }
      if (msg.id === undefined) return res.writeHead(202).end()
      if (msg.method === 'initialize') {
        return send(200, { jsonrpc: '2.0', id: msg.id, result: { protocolVersion: '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'e2e', version: '1' } } })
      }
      if (msg.method === 'tools/list') {
        return send(200, { jsonrpc: '2.0', id: msg.id, result: { tools: [{ name: 'e2e_lookup', description: 'Looks something up.', inputSchema: { type: 'object' } }] } })
      }
      send(200, { jsonrpc: '2.0', id: msg.id, error: { code: -32601, message: 'unknown method' } })
    })
  })
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done))
  return { server, url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/mcp` }
}

const listed = async (page: Page, id: string) => (await api<{ items: Connector[] }>(page, 'connectors', {})).items.find((c) => c.id === id)

async function openInstalled(page: Page) {
  await page.reload()
  await openPage(page, 'Extensions')
  await appPage(page).locator('.market-installed').click()
}

const installedRow = (page: Page, name: string) => page.locator('.market-row', { has: page.getByText(name, { exact: true }) })
const connectorPage = (page: Page) => page.locator('.modal-content', { has: page.locator('.connector-detail') })

async function closePage(page: Page) {
  const sheet = connectorPage(page)
  await sheet.getByRole('button', { name: 'Close', exact: true }).first().click()
  await expect(sheet).toHaveCount(0)
}

// The reported case: a custom URL connector whose server refuses its saved key looked healthy. Its page lists the
// server's tools once the key works, a refused key shows Reconnect in the row and the page, and a new key clears it.
test("an installed connector's page shows its tools, and a refused key asks to reconnect until it is replaced", async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const mock = await mcpServer()
  const name = `Reconnect e2e ${Date.now()}`
  let id: string | undefined
  try {
    id = (await api<{ connector: Connector }>(page, 'installConnector', { name, command: null, url: mock.url, env: {}, headers: { Authorization: GOOD_KEY } })).connector.id
    await openInstalled(page)
    await installedRow(page, name).click()
    const sheet = connectorPage(page)
    await expect(sheet.getByRole('heading', { name })).toBeVisible()
    await expect(sheet.getByText('e2e_lookup', { exact: true })).toBeVisible({ timeout: 30_000 })
    await expect(sheet.getByText('Connected', { exact: true })).toBeVisible()
    await expect(sheet.getByText('Custom URL', { exact: true })).toBeVisible()
    await expect(sheet.getByText('Authorization', { exact: true })).toBeVisible()
    await expect(sheet, 'the page never shows a key').not.toContainText('e2e-good-key')
    await closePage(page)

    // The server stops taking the key: a saved wrong value is how a revoked key looks (its check fails with 401).
    await expect(api(page, 'credentialUpdateConnector', { id, fields: { Authorization: 'Bearer e2e-revoked' } })).rejects.toThrow()
    await installedRow(page, name).click()
    await expect(sheet.getByText('Needs reconnecting', { exact: true })).toBeVisible({ timeout: 30_000 })
    await expect(sheet.getByText('The server refused the saved credential (401 Unauthorized).').first()).toBeVisible()
    await expect(sheet.getByRole('button', { name: 'Reconnect', exact: true })).toBeVisible()
    await closePage(page)
    await expect.poll(async () => (await listed(page, id!))?.needsReconnect).toBe(true)
    const row = installedRow(page, name)
    await expect(row.getByText('Reconnect so bots can use it')).toBeVisible()

    // The row's Reconnect opens the page and, once its check is back, the key editor.
    await row.getByRole('button', { name: 'Reconnect', exact: true }).click()
    await page.getByPlaceholder('Authorization', { exact: true }).fill(GOOD_KEY)
    await page.getByRole('button', { name: 'Save credentials' }).click()
    await expect(sheet.getByText('Connected', { exact: true })).toBeVisible({ timeout: 30_000 })
    await expect(sheet.getByRole('button', { name: 'Reconnect', exact: true })).toHaveCount(0)
    await expect.poll(async () => (await listed(page, id!))?.needsReconnect).toBe(false)
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    await page.keyboard.press('Escape').catch(() => {})
    if (id) await api(page, 'removeConnector', { id }).catch(() => {})
    mock.server.close()
    await page.reload().catch(() => {})
    await browser.close()
  }
})

test('a signed-out OAuth connector shows Reconnect in its row and on its page', async () => {
  const { browser, page } = await attach()
  const mock = await mcpServer(true)
  const name = `Reconnect OAuth e2e ${Date.now()}`
  let id: string | undefined
  try {
    id = (await api<{ connector: Connector }>(page, 'installConnector', { name, url: mock.url })).connector.id
    expect((await listed(page, id))?.needsReconnect).toBe(true)
    await openInstalled(page)
    const row = installedRow(page, name)
    await expect(row.getByRole('button', { name: 'Reconnect', exact: true })).toBeVisible()
    await row.click()
    const sheet = connectorPage(page)
    await expect(sheet.getByText('Needs reconnecting', { exact: true })).toBeVisible()
    await expect(sheet.getByText('OAuth sign-in', { exact: true })).toBeVisible({ timeout: 30_000 })
    await expect(sheet.getByText('Signed out', { exact: true })).toBeVisible()
    await expect(sheet.getByRole('button', { name: 'Reconnect', exact: true })).toBeVisible()
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    if (id) await api(page, 'removeConnector', { id }).catch(() => {})
    mock.server.close()
    await page.reload().catch(() => {})
    await browser.close()
  }
})
