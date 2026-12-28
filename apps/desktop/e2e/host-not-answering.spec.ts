import { test, expect, type Page } from '@playwright/test'
import { attach, freezeHost } from './sandbox.ts'
import type { HostSnapshot } from '../src/shared/ipc.ts'

const state = (page: Page) =>
  page.evaluate(async () => {
    const host = (window as unknown as { codync: { host: { snapshot(): Promise<HostSnapshot> } } }).codync.host
    return (await host.snapshot()).state
  })

// The host check (src/shared/host-setup.ts) on the real app: a host that stops answering is a failed
// host after six checks, said as nothing answering, and attached again by itself once it answers.
test('a host that stops answering is shown as not responding, and comes back by itself', async () => {
  test.setTimeout(150_000)
  const { browser, page } = await attach()
  let thaw: (() => void) | undefined
  try {
    await expect.poll(() => state(page)).toEqual({ kind: 'running' })
    thaw = freezeHost()
    // Six failed checks five seconds apart, each waiting up to 2 s for the frozen host.
    await expect.poll(() => state(page), { timeout: 70_000, intervals: [1000] })
      .toEqual({ kind: 'failed', message: "The host isn't responding. See the log for details." })
    thaw()
    thaw = undefined
    await expect.poll(() => state(page), { timeout: 20_000, intervals: [500] }).toEqual({ kind: 'running' })
  } finally {
    thaw?.()
    await browser.close()
  }
})
