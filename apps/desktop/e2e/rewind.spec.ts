import { test, expect, type Page } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { canRewind } from '../src/shared/rewind.ts'
import { animationsDone, api, attach, echoBot, steerBot } from './sandbox.ts'

type History = { entries: { kind: string; data: { text?: string; status?: string } }[] }

async function skipOnOlderHost(page: Page) {
  const { version } = await api<{ version: string }>(page, 'hello', {})
  test.skip(!canRewind(version), `the sandbox host (${version}) can't rewind yet`)
}

test('Rewind to here takes the message and what followed out of the chat, refills the box, and the next message goes on from there', async () => {
  const { browser, page } = await attach()
  const name = `Rewind e2e ${Date.now()}`
  let botId: string | undefined
  try {
    await skipOnOlderHost(page)
    const bot = await echoBot(page, name)
    botId = bot.id
    // The scripted agent logs each session it opens to calls.jsonl in the bot's own folder.
    const opened = () => readFileSync(join(bot.cwd, 'calls.jsonl'), 'utf8').split('\n').filter((l) => l.includes('"session/new"')).length
    await page.locator('.roster-row', { hasText: name }).click()
    const transcript = page.locator('.transcript')
    await api(page, 'send', { botId, text: 'rw-one' })
    await expect(page.locator('.message.agent', { hasText: 'rw-one' })).toBeVisible({ timeout: 20_000 })
    await api(page, 'send', { botId, text: 'rw-two' })
    await expect(page.locator('.message.agent', { hasText: 'rw-two' })).toBeVisible({ timeout: 20_000 })
    expect(opened()).toBe(1)

    // Hovering the user's own message shows Rewind beside Reply.
    const two = page.locator('.message.user', { hasText: 'rw-two' })
    await two.hover()
    const rewind = two.getByRole('button', { name: 'Rewind to here' })
    await expect(rewind).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('rewind-hover.png') })
    await rewind.click()
    const dialog = page.getByRole('alertdialog').filter({ hasText: 'Rewind to this message?' })
    await expect(dialog).toContainText('Messages to other bots, tasks, routines and files made since stay.')
    // Its turn started in the bot's own folder, which keeps versions: the folder can go back too.
    await expect(dialog.getByRole('button', { name: 'Rewind with folder' })).toBeVisible()
    await animationsDone(dialog)
    await page.screenshot({ path: test.info().outputPath('rewind-dialog.png') })
    await dialog.getByRole('button', { name: 'Rewind', exact: true }).click()

    // Gone from the chat, and the host's history; back in the box.
    await expect(transcript).not.toContainText('rw-two')
    await expect(transcript).toContainText('rw-one')
    const box = page.locator('.composer:not(.thread-chat .composer) .composer-input')
    await expect(box).toHaveText('rw-two')
    const { entries } = await api<History>(page, 'history', { botId })
    expect(entries.some((e) => e.data.text?.includes('rw-two'))).toBe(false)
    await page.screenshot({ path: test.info().outputPath('rewind-refilled.png') })

    // Edited and sent: a new session, told the chat up to the point and nothing after it.
    await box.fill('rw-three')
    await box.press('Enter')
    const reply = page.locator('.message.agent', { hasText: 'rw-three' })
    await expect(reply).toBeVisible({ timeout: 20_000 })
    expect(opened(), 'the next message starts a new session').toBe(2)
    await expect(reply).toContainText('rewound it to an earlier point')
    await expect(reply).toContainText('rw-one')
    await expect(reply).not.toContainText('rw-two')
    await page.screenshot({ path: test.info().outputPath('rewind-continued.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('Esc twice stops a running turn; Esc once does not', async () => {
  const { browser, page } = await attach()
  const name = `Double Esc e2e ${Date.now()}`
  let botId: string | undefined
  try {
    await skipOnOlderHost(page)
    const bot = await steerBot(page, name, 60)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'esc-first' })
    const stopped = async () => (await api<History>(page, 'history', { botId })).entries.some((e) => e.data.text === 'Stopped.')
    // While the turn runs, the box's send button is Stop.
    const stop = page.locator('.composer-send.interrupt, .composer-send[aria-label="Stop"]')
    await expect(stop).toBeVisible({ timeout: 20_000 })

    await page.locator('.transcript').click()
    await page.keyboard.press('Escape')
    // eslint-disable-next-line no-restricted-syntax -- a check that one Esc does NOT stop the turn, past the 500 ms pair window
    await page.waitForTimeout(800)
    expect(await stopped(), 'a single Esc keeps the turn going').toBe(false)
    await expect(stop).toBeVisible()

    await page.keyboard.press('Escape')
    await page.keyboard.press('Escape')
    await expect.poll(stopped, { timeout: 20_000 }).toBe(true)
    await expect(page.locator('.transcript')).toContainText('Stopped.')
    await page.screenshot({ path: test.info().outputPath('double-esc-stopped.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
