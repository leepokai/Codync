import { test, expect } from '@playwright/test'
import { resolve } from 'node:path'
import type { Hello } from '../src/shared/models'
import { api, attach } from './sandbox.ts'

// The window loads it from the dev server, which serves files under apps/ by path.
const fixture = `/@fs${resolve(__dirname, 'update-keeps-work-fixture.tsx')}`
const KEEPS = "Bots and threads won't be interrupted."

test('a Mac host says it keeps bots working through an update', async () => {
  const { browser, page } = await attach()
  try {
    const hello = await api<Hello>(page, 'hello', {})
    expect(hello.keepsWork).toBe(process.platform !== 'win32')
  } finally {
    await browser.close()
  }
})

test("the Codync row's Update offer says bots and threads won't be interrupted only where they keep working", async () => {
  const { browser, page } = await attach()
  try {
    await page.evaluate(() => localStorage.setItem('appLanguage', JSON.stringify('en')))
    await page.reload()
    await page.evaluate(async (path) => {
      const { mount } = await import(path) as typeof import('./update-keeps-work-fixture.tsx')
      ;(window as unknown as { unmountRows: () => void }).unmountRows = mount()
    }, fixture)
    const mac = page.locator('.e2e-keeps-work-0')
    await expect(mac).toContainText(`Version 2.57.0 is available. ${KEEPS}`)
    await expect(mac.getByRole('button', { name: 'Update' })).toBeVisible()
    for (const other of ['.e2e-keeps-work-1', '.e2e-keeps-work-2']) {
      await expect(page.locator(other)).toContainText('Version 2.57.0 is available.')
      await expect(page.locator(other).getByRole('button', { name: 'Update' })).toBeVisible()
      await expect(page.locator(other)).not.toContainText(KEEPS)
    }
    await page.evaluate(() => localStorage.setItem('appLanguage', JSON.stringify('zh')))
    await page.reload()
    await page.evaluate(async (path) => {
      const { mount } = await import(path) as typeof import('./update-keeps-work-fixture.tsx')
      ;(window as unknown as { unmountRows: () => void }).unmountRows = mount()
    }, fixture)
    await expect(page.locator('.e2e-keeps-work-0')).toContainText('机器人和 thread 不会中断。')
    await expect(page.locator('.e2e-keeps-work-1')).not.toContainText('不会中断')
  } finally {
    await page.evaluate(() => (window as unknown as { unmountRows?: () => void }).unmountRows?.())
    await page.evaluate(() => localStorage.removeItem('appLanguage'))
    await page.reload()
    await browser.close()
  }
})
