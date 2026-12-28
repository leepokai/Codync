import { test, expect } from '@playwright/test'
import type { Hello } from '../src/shared/models'
import { api, attach, e2eModule, hostAuth, sandbox, steerBot } from './sandbox.ts'

// The window loads it from the dev server, which serves files under apps/ by path.
const fixture = e2eModule('update-keeps-work-fixture.tsx')
const KEEPS = "Bots and threads won't be interrupted."

/** What an update asked for now runs into: the work in its way, else that a sandbox's development host installs none. */
async function refusal() {
  const url = `http://127.0.0.1:${sandbox().port}/api/installHostUpdate`
  const res = await fetch(url, { method: 'POST', headers: { ...hostAuth(), 'Content-Type': 'application/json' }, body: '{}' })
  return ((await res.json()) as { error: string }).error
}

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

// #1317: a bot at work held every update back, though its agent works on while the host restarts (not on Windows).
test('an update waits only for the reply its restart would cut off, and names the bot', async () => {
  const { browser, page } = await attach()
  const name = `Update e2e ${Date.now()}`
  const named = `“${name}” is working and an update would interrupt it.`
  const kept = process.platform === 'win32' ? named : 'does not install production updates'
  const made: string[] = []
  const starts = (botId: string) => expect.poll(async () =>
    (await api<{ entries: { data: { text?: string } }[] }>(page, 'history', { botId })).entries.some((e) => e.data.text === 'Working'), { timeout: 30_000 }).toBe(true)
  try {
    const bot = await steerBot(page, name, 60)
    made.push(bot.id)
    await api(page, 'send', { botId: bot.id, text: 'go' })
    await starts(bot.id)
    // Codync's sandbox is off for a new bot, so its agent is one the next host takes over.
    await expect.poll(refusal, { timeout: 20_000 }).toContain(kept)

    // So is its agent in a group.
    const { bot: group } = await api<{ bot: { id: string } }>(page, 'createBot', { name: `${name} group`, kind: 'group', members: [bot.id] })
    made.push(group.id)
    await api(page, 'send', { botId: group.id, text: `@${name} go` })
    await starts(group.id)
    await expect.poll(refusal, { timeout: 20_000 }).toContain(kept)
  } finally {
    for (const botId of made.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
