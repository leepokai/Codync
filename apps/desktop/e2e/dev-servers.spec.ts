import { test, expect, type Page } from '@playwright/test'
import { mkdirSync, rmSync } from 'node:fs'
import { createConnection } from 'node:net'
import { homedir } from 'node:os'
import { join } from 'node:path'
import { SANDBOX_PREFIX } from '../src/shared/dev-sandbox.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, sandbox } from './sandbox.ts'

/** A scripted agent whose turn leaves a server running on the port it is given. */
const serverAgent = join(__dirname, '../../../host/tests/fixtures/shell_server_agent.py')

/** A port nothing listens on yet, below the range the system picks from. */
const freePort = () => 20_000 + Math.floor(Math.random() * 10_000)

/** Whether something on this computer listens on `port`. */
const listens = (port: number) =>
  new Promise<boolean>((resolve) => {
    const socket = createConnection({ host: '127.0.0.1', port })
    socket.once('error', () => resolve(false))
    socket.once('connect', () => {
      socket.destroy()
      resolve(true)
    })
  })

/** A bot of its own, its chat open. Without a `command` its agent never runs: the servers come through the host's API. */
async function openBot(page: Page, name: string, command = 'unused') {
  await page.reload()
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command, connectors: [], mode: 'approveAll' })
  await page.locator('.roster-row', { hasText: name }).click()
  return bot.id
}

const start = (page: Page, botId: string, command: string, name: string) =>
  api<{ id: string }>(page, 'chatCall', { botId, name: 'start_dev_server', arguments: { command, name } })

async function pick(page: Page, row: ReturnType<Page['locator']>, title: string) {
  await row.hover()
  await row.locator('.dev-server-more').click()
  await page.locator('.menu-row', { hasText: title }).click()
}

test('a dev server shows its port in the title, and the details open, log, stop, start and remove it', async () => {
  const { browser, page } = await attach()
  const name = `Dev server e2e ${Date.now()}`
  const port = freePort()
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    const pill = page.locator('.title-pill')
    await expect(pill).toContainText(name)
    await expect(pill).not.toContainText(`:${port}`)

    // A bare listener, not `python3 -m http.server`: that one binds, then looks up the address's host name before it
    // listens, which on a CI runner can take longer than the 5 s the port is waited for.
    // sleep-ok: the fixture process holds its port until the host kills it
    await start(page, botId, `python3 -c "import socket, time; s = socket.create_server(('127.0.0.1', ${port})); time.sleep(3600)"`, 'web')
    await expect(pill).toContainText(`:${port}`)

    await pill.click()
    const row = page.locator('.dev-server-row', { hasText: 'web' })
    await expect(row).toContainText(`:${port}`)

    await row.hover()
    await row.locator('.dev-server-more').click()
    await expect(page.getByText('Copy address')).toBeVisible()
    await page.locator('.menu-row', { hasText: 'Logs' }).click()
    await expect(page.locator('.modal-content')).toContainText('socket.create_server')
    await page.keyboard.press('Escape')
    await expect(page.locator('.modal-content')).toBeHidden()

    await pick(page, row, 'Stop')
    await expect(row).toContainText('Stopped')
    await expect(pill).not.toContainText(`:${port}`)

    await pick(page, row, 'Start')
    await expect(row).toContainText(`:${port}`)
    await expect(pill).toContainText(`:${port}`)

    await pick(page, row, 'Stop')
    await expect(row).toContainText('Stopped')
    await pick(page, row, 'Remove')
    await expect(page.locator('.dev-server-row')).toHaveCount(0)
    await expect(page.getByText('Dev servers')).toBeHidden()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a server an agent leaves running shows its port in the title, and the details stop it', async () => {
  const { browser, page } = await attach()
  const port = freePort()
  let botId: string | undefined
  try {
    botId = await openBot(page, `Left server e2e ${Date.now()}`, `${fixtureCommand(serverAgent)} ${port}`)
    await api(page, 'send', { botId, text: 'run it' })
    // The host looks for what an agent left listening every 10 s.
    const pill = page.locator('.title-pill')
    await expect(pill).toContainText(`:${port}`, { timeout: 30_000 })

    await openDetails(page, 'Details')
    const row = page.locator('.dev-server-row')
    await expect(row).toContainText(`:${port}`)
    await row.hover()
    await row.locator('.dev-server-more').click()
    // The host didn't start it, so it has no log and can't start it again.
    await expect(page.locator('.menu-row')).toHaveText([/Copy address/, /Stop.*it stops with the bot/])
    expect(await listens(port)).toBe(true)
    await page.locator('.menu-row', { hasText: 'Stop' }).click()
    // Its row goes before the server does, so the port is asked too.
    await expect(row).toHaveCount(0)
    await expect(pill).not.toContainText(`:${port}`)
    await expect.poll(() => listens(port)).toBe(false)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a failing command shows Failed to start, and its row opens the log with how it ended', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    botId = await openBot(page, `Dev server failure e2e ${Date.now()}`)
    await start(page, botId, 'echo no such script&& exit 3', 'docs')
    const pill = page.locator('.title-pill')
    await expect(pill).toContainText('Failed to start')

    await pill.click()
    const row = page.locator('.dev-server-row', { hasText: 'docs' })
    await expect(row).toContainText('Failed to start')
    await row.locator('.dev-server-open').click()
    const logs = page.locator('.modal-content')
    await expect(logs).toContainText('Exit code 3')
    await expect(logs).toContainText('no such script')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a server on many ports stays one line: the ports give way and the name keeps its room', async () => {
  const { browser, page } = await attach()
  const first = freePort()
  let botId: string | undefined
  try {
    botId = await openBot(page, `Dev server ports e2e ${Date.now()}`)
    // sleep-ok: the fixture process holds its ports until the host kills it
    const listen = `import socket, time; held = [socket.create_server(('127.0.0.1', p)) for p in range(${first}, ${first + 9})]; time.sleep(3600)`
    await start(page, botId, `python3 -c "${listen}"`, 'many')
    await openDetails(page, 'Details')
    const row = page.locator('.dev-server-row', { hasText: 'many' })
    await expect(row).toContainText(`:${first + 8}`)
    const [rowBox, nameBox, card] = await Promise.all([row.boundingBox(), row.locator('.dev-server-name').boundingBox(), row.locator('..').boundingBox()])
    expect(nameBox?.width).toBeGreaterThanOrEqual(79)
    expect(rowBox?.height).toBeLessThan(60)
    expect((rowBox?.x ?? 0) + (rowBox?.width ?? 0)).toBeLessThanOrEqual((card?.x ?? 0) + (card?.width ?? 0) + 1)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("a log that can't be read says why, and a missing one reads as no output", async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    botId = await openBot(page, `Dev server log e2e ${Date.now()}`)
    const { id } = await start(page, botId, 'echo finished', 'docs')
    await openDetails(page, 'Details')
    const row = page.locator('.dev-server-row', { hasText: 'docs' })
    await expect(row).toContainText('Stopped')

    // A folder in its place: reading it fails on every system, unlike file permissions.
    const log = join(homedir(), SANDBOX_PREFIX + sandbox().name, 'dev-servers', `${id}.log`)
    rmSync(log)
    mkdirSync(log)
    await pick(page, row, 'Logs')
    const logs = page.locator('.modal-content')
    await expect(logs).toContainText('reading')
    await expect(logs).not.toContainText('No output yet')

    rmSync(log, { recursive: true })
    await logs.getByRole('button', { name: 'Try again' }).click()
    await expect(logs).toContainText('No output yet')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
