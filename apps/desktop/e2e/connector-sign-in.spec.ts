import { test, expect } from '@playwright/test'
import { createServer, type Server } from 'node:http'
import type { AddressInfo } from 'node:net'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { answerMcp } from './mcp-server.ts'
import { api, attach } from './sandbox.ts'

type Connector = { id: string; name: string; auth?: string }

// `CONNECT <connectorId>` asks for that connector with the connectors tools' request_connection.
const requestAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/connection_request_agent.py')

/** A remote MCP server whose sign-in registration accepts only one loopback redirect URI, like Upwork (#440). */
async function loopbackOnlyServer() {
  const registrations: string[][] = []
  const server: Server = createServer((req, res) => {
    const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`
    const send = (status: number, body: unknown) => res.writeHead(status, { 'content-type': 'application/json' }).end(JSON.stringify(body))
    const url = new URL(req.url ?? '/', base)
    let raw = ''
    req.on('data', (chunk) => (raw += chunk))
    req.on('end', () => {
      if (url.pathname === '/mcp') {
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
        return res.writeHead(302, { location: back.toString() }).end()
      }
      if (url.pathname === '/token') return send(200, { access_token: 'e2e-token', token_type: 'Bearer', expires_in: 3600 })
      send(404, {})
    })
  })
  await new Promise<void>((done) => server.listen(0, '127.0.0.1', done))
  return { server, registrations, url: `http://127.0.0.1:${(server.address() as AddressInfo).port}/mcp` }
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
    await expect
      .poll(async () => (await api<{ items: Connector[] }>(page, 'connectors', {})).items.find((c) => c.id === id)?.auth)
      .toBe('signedIn')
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
  const botIds: string[] = []
  let id: string | undefined
  try {
    id = (await api<{ connector: Connector }>(page, 'installConnector', { name, url: mock.url })).connector.id
    for (const asker of ['Pressed', 'Untouched']) {
      const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
        name: `${asker} ${name}`, backend: 'custom', command: fixtureCommand(requestAgent), connectors: [id], skills: [], notify: false,
      })
      botIds.push(bot.id)
      await api(page, 'send', { botId: bot.id, text: `CONNECT ${id}` })
    }
    const row = (asker: string) => page.locator('.roster-row', { hasText: `${asker} ${name}` })
    await expect(row('Untouched').locator('[data-dot="needsYou"]')).toHaveCount(1)
    await row('Pressed').click()
    const card = page.locator('.request-card', { hasText: name })
    const connect = card.getByRole('button', { name: 'Connect', exact: true })
    for (const press of ['first', 'second']) {
      await connect.click()
      await expect(card.locator('.spinner'), `the ${press} press waits for the browser`).toBeVisible()
      await expect(connect).toBeEnabled()
    }

    // The user signs in on another device: neither card is pressed again.
    const plan = await api<{ url: string }>(page, 'connectorSignIn', { id, showsCode: true })
    expect((await fetch(plan.url)).ok).toBe(true)
    for (const asker of ['Pressed', 'Untouched']) {
      await row(asker).click()
      await expect(card.getByText('Connected', { exact: true })).toBeVisible({ timeout: 30_000 })
      await expect(card.getByRole('button')).toHaveCount(0)
      await expect(page.locator('.transcript .message.agent', { hasText: /^ok$/ }), 'the bot goes on').toHaveCount(1, { timeout: 20_000 })
    }
    await expect(page.locator('.roster-row', { hasText: name }).locator('[data-dot="needsYou"]')).toHaveCount(0)
  } finally {
    for (const botId of botIds) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (id) await api(page, 'removeConnector', { id }).catch(() => {})
    mock.server.close()
    await browser.close()
  }
})
