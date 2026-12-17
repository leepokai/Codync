import { expect, test } from '@playwright/test'
import { resolve } from 'node:path'
import { attach } from './sandbox.ts'

const fixturePath = resolve(__dirname, 'thread-card-reconnect-fixture.tsx').replace(/\\/g, '/')
const fixture = fixturePath.startsWith('/') ? `/@fs${fixturePath}` : `/@fs/${fixturePath}`
type Fixture = Awaited<ReturnType<typeof import('./thread-card-reconnect-fixture.tsx').mount>>

declare global {
  interface Window { threadCardReconnect?: Fixture }
}

test('a mounted needs-you thread finds its older approval after reconnecting', async () => {
  const { browser, page } = await attach()
  try {
    await page.evaluate(async (path) => {
      const { mount } = await import(path) as typeof import('./thread-card-reconnect-fixture.tsx')
      window.threadCardReconnect = await mount()
    }, fixture)
    const thread = page.locator('.e2e-thread-card-reconnect .thread-chat')
    const reads = () => page.evaluate(() => window.threadCardReconnect!.reads())
    await expect(thread).toBeVisible()
    await expect.poll(reads).toBe(1)
    await page.evaluate(async () => {
      const fixture = window.threadCardReconnect!
      fixture.drop()
      await fixture.reconnect()
      fixture.answer(0)
    })
    await expect.poll(reads).toBe(2)
    await page.evaluate(() => window.threadCardReconnect!.answer(1))
    await expect(thread.getByText('Approve the older request')).toHaveCount(0)
    await page.evaluate(() => window.threadCardReconnect!.finishReplay())
    await expect.poll(reads).toBe(3)
    await page.evaluate(() => window.threadCardReconnect!.answer(2))
    await expect(thread.getByText('Approve the older request')).toBeVisible()
    await expect(thread.getByText('Abandoned approval')).toHaveCount(0)
    expect(await reads()).toBe(3)
  } finally {
    await page.evaluate(() => window.threadCardReconnect?.unmount())
    await browser.close()
  }
})

test('a queued thread message disappears after its removal is confirmed on reconnect', async () => {
  const { browser, page } = await attach()
  try {
    await page.evaluate(async (path) => {
      const { mount } = await import(path) as typeof import('./thread-card-reconnect-fixture.tsx')
      window.threadCardReconnect = await mount('queuedRemoval')
    }, fixture)
    const thread = page.locator('.e2e-thread-card-reconnect .thread-chat')
    const message = thread.getByText('Take back this queued message', { exact: true })
    const removals = () => page.evaluate(() => window.threadCardReconnect!.removals())
    await expect(message).toBeVisible()
    await thread.getByRole('button', { name: 'Remove', exact: true }).click()
    await expect.poll(removals).toBe(1)
    await expect(message).toBeVisible()
    await page.evaluate(async () => {
      const fixture = window.threadCardReconnect!
      fixture.drop()
      await fixture.reconnect()
      fixture.finishReplay()
    })
    await expect(message).toHaveCount(0)
    await expect(thread.getByRole('button', { name: 'Remove', exact: true })).toHaveCount(0)
    expect(await page.evaluate(() => window.threadCardReconnect!.removalChecks())).toBe(1)
    expect(await removals()).toBe(1)
  } finally {
    await page.evaluate(() => window.threadCardReconnect?.unmount())
    await browser.close()
  }
})
