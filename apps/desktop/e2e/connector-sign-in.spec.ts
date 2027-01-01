import { test, expect, type Page } from '@playwright/test'
import { createServer, type Server } from 'node:http'
import type { AddressInfo } from 'node:net'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { answerMcp } from './mcp-server.ts'
import { api, attach } from './sandbox.ts'

type Connector = { id: string; name: string; auth?: string; needsReconnect?: boolean }

// `CONNECT <connectorId>` asks for that connector with the connectors tools' request_connection.
const requestAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/connection_request_agent.py')

/**
 * A remote MCP server whose sign-in registration accepts only one loopback redirect URI, like Upwork (#440). After
 * `refuse()` it takes no sign-in it gave before, until the person approves once more.
 */
async function loopbackOnlyServer() {
  const registrations: string[][] = []
  let refuses = false
  const server: Server = createServer((req, res) => {
    const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`
    const send = (status: number, body: unknown) => res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(body))
    const url = new URL(req.url ?? '/', base)
    let raw = ''
    req.on('data', (chunk) => (raw += chunk))
    req.on('end', () => {
      if (url.pathname === '/mcp') {
        if (refuses) return res.writeHead(403).end()
        if (req.headers.authorization === 'Bearer e2e-token') return answerMcp(req, raw, res)
        return res.writeHead(401, { 'www-authenticate': 'Bearer' }).end()
      }
      if (url.pathname === '/.well-known/oauth-authorization-server') {
        return send(200, { issuer: base, authorization_endpoint: `${base}/authorize`, token_endpoint: `${base}/token`, registration_endpoint: `${base}/register` })
      }
      if (url.pathname === '/register') {
        const uris = (JSON.parse(raw) as { redirect_uris: string[] }).redirect_uris
        registrations.push(uris)
        if (uris.length === 1 && uris[0].startsWith('http://127.0.0.1:')) return send(201, { client_id: 'loopback-only' })
        return send(400, { error: 'invalid_redirect_uri', error_description: 'only loopback redirect URIs are allowed' })
      }
      // The person approves at once: back to the redirect URI with a code.
      if (url.pathname === '/authorize') {
        const back = new URL(url.searchParams.get('redirect_uri') ?? '')
        back.searchParams.set('code', 'e2e-code')
        back.searchParams.set('state', url.searchParams.get('state') ?? '')
        refuses = false
        return res.writeHead(302, { location: back.toString() }).end()
      }
      if (url.pathname === '/token') return send(200, { access_token: 'e2e-token', token_type: 'Bearer', expires_in: 3600 })
      send(404, {})
    })
  })
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done))
  return { server, registrations, refuse: () => { refuses = true }, url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/mcp` }
}

const listed = async (page: Page, id: string) => (await api<{ items: Connector[] }>(page, 'connectors', {})).items.find((c) => c.id === id)

/** The user signs in to connector `id` away from the app's own pages: on another device, say. */
async function signInElsewhere(page: Page, id: string) {
  const plan = await api<{ url: string }>(page, 'connectorSignIn', { id, showsCode: true })
  // The browser's part: the server sends it back to this host's loopback page, which finishes the sign-in.
  expect((await fetch(plan.url)).ok).toBe(true)
}

/** A bot that has connector `id` on and asks the user to connect it; the bot's id. */
async function askingBot(page: Page, name: string, id: string) {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: fixtureCommand(requestAgent), connectors: [id], skills: [], notify: false,
  })
  await api(page, 'send', { botId: bot.id, text: `CONNECT ${id}` })
  return bot.id
}

const rosterRow = (page: Page, name: string) => page.locator('.roster-row', { hasText: name })
const connectButton = (page: Page) => page.locator('.request-card').getByRole('button', { name: 'Connect', exact: true })

/** Connect has opened the sign-in page, and can be pressed again while that waits. */
async function expectWaitingForBrowser(page: Page, why: string) {
  await expect(page.locator('.request-card .spinner'), why).toBeVisible()
  await expect(connectButton(page)).toBeEnabled()
}

/** The open chat's card was answered, and its bot goes on. */
async function expectAnswered(page: Page) {
  await expect(page.locator('.request-card').getByText('Connected', { exact: true })).toBeVisible({ timeout: 30_000 })
  await expect(page.locator('.request-card').getByRole('button')).toHaveCount(0)
  await expect(page.locator('.transcript .message.agent', { hasText: /^ok$/ }), 'the bot goes on').toHaveCount(1, { timeout: 20_000 })
}

test('signing in on the computer to a server that accepts only the loopback redirect URI works', async () => {
  const { browser, page } = await attach()
  const mock = await loopbackOnlyServer()
  const name = `Loopback-only e2e ${Date.now()}`
  let id: string | undefined
  try {
    id = (await api<{ connector: Connector }>(page, 'installConnector', { name, url: mock.url })).connector.id
    const plan = await api<{ url: string; callback?: string }>(page, 'connectorSignIn', { id, showsCode: true })
    const authorize = new URL(plan.url)
    expect(authorize.searchParams.get('client_id')).toBe('loopback-only')
    expect(authorize.searchParams.get('redirect_uri')).toMatch(/^http:\/\/127\.0\.0\.1:\d+\/oauth\/callback$/)
    // Never more than the both-URIs try and the loopback-only one.
    expect(mock.registrations.at(-1)).toHaveLength(1)
    expect(mock.registrations.length).toBeLessThanOrEqual(2)

    // The browser's part: the server sends it back to this host's loopback page, which finishes the sign-in.
    expect((await fetch(plan.url)).ok).toBe(true)
    await expect.poll(async () => (await listed(page, id!))?.auth).toBe('signedIn')
  } finally {
    if (id) await api(page, 'removeConnector', { id }).catch(() => {})
    mock.server.close()
    await browser.close()
  }
})

// A page the user left without signing in kept Connect greyed for minutes, and the card stayed for a day even after they
// signed in from somewhere else (#1900). The page never opens here: a headless run opens none (src/main/headless.ts).
test('Connect can be pressed again while its page waits, and a sign-in from elsewhere answers the chats that asked', async () => {
  const { browser, page } = await attach()
  const mock = await loopbackOnlyServer()
  const name = `Sign-in cards e2e ${Date.now()}`
  const askers = [`Pressed ${name}`, `Untouched ${name}`]
  const botIds: string[] = []
  let id: string | undefined
  try {
    id = (await api<{ connector: Connector }>(page, 'installConnector', { name, url: mock.url })).connector.id
    for (const asker of askers) botIds.push(await askingBot(page, asker, id))
    await expect(rosterRow(page, askers[1]).locator('[data-dot="needsYou"]')).toHaveCount(1)
    await rosterRow(page, askers[0]).click()
    for (const press of ['first', 'second']) {
      await connectButton(page).click()
      await expectWaitingForBrowser(page, `the ${press} press waits for the browser`)
    }

    await signInElsewhere(page, id)
    for (const asker of askers) {
      await rosterRow(page, asker).click()
      await expectAnswered(page)
    }
    await expect(rosterRow(page, name).locator('[data-dot="needsYou"]')).toHaveCount(0)
  } finally {
    for (const botId of botIds) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (id) await api(page, 'removeConnector', { id }).catch(() => {})
    mock.server.close()
    await browser.close()
  }
})

// Connect only checked the refused sign-in again, which fails each time: nobody could complete the card.
test('Connect signs in again when the server refuses the sign-in its connector holds', async () => {
  const { browser, page } = await attach()
  const mock = await loopbackOnlyServer()
  const name = `Refused sign-in e2e ${Date.now()}`
  let id: string | undefined
  let botId: string | undefined
  try {
    id = (await api<{ connector: Connector }>(page, 'installConnector', { name, url: mock.url })).connector.id
    await signInElsewhere(page, id)
    await expect.poll(async () => (await listed(page, id!))?.auth).toBe('signedIn')
    mock.refuse()
    await expect(api(page, 'connectorVerify', { id })).rejects.toThrow()
    expect(await listed(page, id)).toMatchObject({ auth: 'signedIn', needsReconnect: true })

    botId = await askingBot(page, name, id)
    await rosterRow(page, name).click()
    await connectButton(page).click()
    await expectWaitingForBrowser(page, 'Connect waits for a new sign-in')
    await signInElsewhere(page, id)
    await expectAnswered(page)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (id) await api(page, 'removeConnector', { id }).catch(() => {})
    mock.server.close()
    await browser.close()
  }
})
