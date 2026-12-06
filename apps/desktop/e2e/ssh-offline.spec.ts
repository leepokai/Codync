import { test, expect, type Page } from '@playwright/test'
import { homedir } from 'node:os'
import { connect, createServer, type Server, type Socket } from 'node:net'
import type { SSHProfile, SSHState } from '../src/shared/ssh.ts'
import { attach } from './sandbox.ts'

// A real SSH computer with Codync Dev's host, reached through a local proxy this test can cut: forwarding, then a
// computer that takes the connection and never answers (asleep, off the network), then forwarding again.
// CODYNC_E2E_SSH=address:port,user,key file[,host port] — e.g. `100.67.99.40:22,me,~/.ssh/mac-mini,19223`.
const target = process.env.CODYNC_E2E_SSH?.split(',')

class Cuttable {
  private server: Server
  private open = new Set<Socket>()
  forwarding = true

  constructor(host: string, port: number) {
    this.server = createServer((client) => {
      this.open.add(client)
      client.on('close', () => this.open.delete(client))
      client.on('error', () => {})
      // Away: the TCP connection opens and the banner arrives, then nothing (ssh's ConnectTimeout doesn't cover this).
      if (!this.forwarding) return void client.write('SSH-2.0-OpenSSH_9.9\r\n')
      const upstream = connect(port, host)
      this.open.add(upstream)
      upstream.on('close', () => { this.open.delete(upstream); client.destroy() })
      upstream.on('error', () => client.destroy())
      client.on('close', () => upstream.destroy())
      client.pipe(upstream).pipe(client)
    })
  }

  listen() {
    return new Promise<number>((resolve) => this.server.listen(0, '127.0.0.1', () => resolve((this.server.address() as { port: number }).port)))
  }

  cut() {
    this.forwarding = false
    for (const s of this.open) s.destroy()
  }

  close() {
    this.cut()
    this.server.close()
  }
}

const sshState = (page: Page) => page.evaluate(() => window.codync.ssh.state()) as Promise<SSHState>

test('an SSH computer that goes away shows offline in the list and comes back on its own', async () => {
  test.skip(!target || target.length < 3, 'Set CODYNC_E2E_SSH to an SSH computer with Codync Dev: see the top of this file.')
  test.setTimeout(420_000)
  const [address, user, key, hostPort = '19223'] = target!
  const [host, port] = address.split(':')
  const proxy = new Cuttable(host, Number(port ?? 22))
  const local = await proxy.listen()
  const id = 'e2e-ssh-offline'
  const profile: SSHProfile = { id, host: '127.0.0.1', port: local, user, identityFile: key.replace(/^~/, homedir()), remotePort: Number(hostPort), computerId: null, name: 'E2E away' }
  const { browser, page } = await attach()
  try {
    await page.evaluate((id) => window.codync.ssh.remove(id), id)
    expect(await page.evaluate((p) => window.codync.ssh.save(p), profile)).toBeNull()
    // The proxy's port is new to known_hosts: trust the key it shows (the sandbox's own known_hosts).
    await expect.poll(async () => (await sshState(page)).status[id]?.kind, { timeout: 30_000 }).toMatch(/confirmHostKey|connected/)
    if ((await sshState(page)).status[id]?.kind === 'confirmHostKey') await page.evaluate((id) => window.codync.ssh.trustHostKey(id), id)
    await expect.poll(async () => (await sshState(page)).attachments.some((a) => a.profileId === id), { timeout: 60_000 }).toBe(true)
    const computerId = (await sshState(page)).attachments.find((a) => a.profileId === id)!.computer.id
    const heading = page.locator(`[data-computer-heading="${computerId}"]`)
    await expect(heading).toHaveAttribute('aria-label', /Connected$/, { timeout: 30_000 })

    proxy.cut()
    // Listed, offline, while it reconnects: never dropped from the list, never "not installed".
    await expect(heading).toHaveAttribute('aria-label', /Offline$/, { timeout: 30_000 })
    // Past `run`'s 30 s kill of a hung ssh, twice (the shell probe and the info command).
    for (let i = 0; i < 14; i++) {
      // eslint-disable-next-line no-restricted-syntax -- checks it does NOT become "not installed" over time
      await page.waitForTimeout(5_000)
      const kind = (await sshState(page)).status[id]?.kind
      expect(kind).toMatch(/retrying|connecting/)
      await expect(heading).toHaveAttribute('aria-label', /Offline$/)
    }
    await expect(page.getByText(/Host not installed|isn't installed|codync-host install/)).toHaveCount(0)

    proxy.forwarding = true
    await expect(heading).toHaveAttribute('aria-label', /Connected$/, { timeout: 120_000 })

    // Reconnect on the heading: cut again, let an attempt hang, bring the computer back, and press it. It tries at
    // once (the hung attempt would hold on for up to 30 s), showing a spinner while it runs.
    const section = page.locator(`[data-computer-section="${computerId}"]`)
    const reconnect = section.getByRole('button', { name: 'Reconnect' })
    await expect(reconnect).toHaveCount(0)
    proxy.cut()
    await expect(heading).toHaveAttribute('aria-label', /Offline$/, { timeout: 30_000 })
    await expect(reconnect).toBeVisible()
    await expect.poll(async () => (await sshState(page)).status[id]?.kind, { timeout: 60_000 }).toBe('connecting')
    proxy.forwarding = true
    await reconnect.click()
    await expect(section.getByRole('status', { name: 'Reconnecting…' })).toBeVisible()
    await expect(heading).toHaveAttribute('aria-label', /Connected$/, { timeout: 20_000 })
    await expect(reconnect).toHaveCount(0)
  } finally {
    await page.evaluate((id) => { window.codync.ssh.disconnect(id); window.codync.ssh.remove(id) }, id).catch(() => {})
    proxy.close()
    await browser.close()
  }
})
