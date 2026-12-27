import { test, expect, type Page } from '@playwright/test'
import type { SSHState } from '../src/shared/ssh.ts'
import { attach } from './sandbox.ts'
import { noSSHD, sshComputer } from './ssh-computer.ts'

// An SSH computer behind a slow link (#1538), simulated: a local sshd reached through a proxy that delays every byte.
const id = 'e2e-ssh-slow-link'
const opening = { kind: 'connecting', step: 'Opening the tunnel…' }

const sshState = (page: Page) => page.evaluate(() => window.codync.ssh.state()) as Promise<SSHState>
const status = async (page: Page) => (await sshState(page)).status[id]
const connected = (page: Page, timeout: number) => expect.poll(() => status(page), { timeout }).toMatchObject({ kind: 'connected' })
/** Looks often: the first retry comes 0.5 to 1 s after the error, and `expect.poll` settles at one look a second. */
const failed = (page: Page, timeout: number) =>
  expect.poll(() => status(page), { timeout, intervals: [100] }).toMatchObject({ kind: 'retrying', message: { phrase: "Couldn't open the tunnel to {name}." } })
const reconnect = (page: Page) => page.evaluate((id) => window.codync.ssh.connect(id), id)

/** Runs `body` with the computer connected once over a fast link, its host key trusted. */
async function withComputer(body: (page: Page, computer: Awaited<ReturnType<typeof sshComputer>>) => Promise<void>) {
  const computer = await sshComputer(id)
  try {
    // Asked before its first start is done, a host has no identity yet, and the app stops there.
    await expect.poll(computer.answers, { timeout: 30_000 }).toBe(true)
    const { browser, page } = await attach()
    try {
      expect(await page.evaluate((p) => window.codync.ssh.save(p), computer.profile)).toBeNull()
      await expect.poll(async () => (await status(page))?.kind, { timeout: 30_000 }).toBe('confirmHostKey')
      await page.evaluate((id) => window.codync.ssh.trustHostKey(id), id)
      await connected(page, 15_000)
      await body(page, computer)
    } finally {
      await page.evaluate((id) => window.codync.ssh.remove(id), id).catch(() => {})
      await browser.close()
    }
  } finally {
    await computer.stop() // Also when `attach` fails: its sshd would go on running.
  }
}

test.beforeEach(() => {
  const missing = noSSHD()
  test.skip(missing !== null, missing ?? '')
})

test('an SSH computer behind a slow link connects', async () => {
  test.setTimeout(180_000)
  await withComputer(async (page, { road }) => {
    road.delay = 1_000
    await reconnect(page)
    await expect.poll(() => status(page), { timeout: 60_000 }).toEqual(opening)
    await connected(page, 60_000)
  })
})

test('a tunnel that never answers ends with an error after a minute', async () => {
  test.setTimeout(180_000)
  await withComputer(async (page, { door }) => {
    door.silent = true
    await reconnect(page)
    await expect.poll(() => status(page), { timeout: 30_000 }).toEqual(opening)
    const since = Date.now()
    await failed(page, 75_000)
    expect(Date.now() - since).toBeGreaterThan(50_000)
  })
})

test('disconnecting, or ssh exiting, ends the wait for a silent tunnel at once', async () => {
  test.setTimeout(120_000)
  await withComputer(async (page, { road, door }) => {
    door.silent = true
    await reconnect(page)
    await expect.poll(() => door.open.size, { timeout: 30_000 }).toBeGreaterThan(0)
    await page.evaluate((id) => window.codync.ssh.disconnect(id), id)
    await expect.poll(() => road.open.size, { timeout: 5_000 }).toBe(0)
    expect(await status(page)).toEqual({ kind: 'idle' })

    await reconnect(page)
    await expect.poll(() => door.open.size, { timeout: 30_000 }).toBeGreaterThan(0)
    road.cut()
    await failed(page, 5_000)
  })
})
