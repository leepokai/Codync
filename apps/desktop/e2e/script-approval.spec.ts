import { test, expect, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, rosterRow } from './sandbox.ts'

// A scripted agent whose script makes two calls, each asking on the script's own call: the first request says only the
// script, the second which call it is. Its long script's request only names the script
// (host/tests/fixtures/script_call_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/script_call_agent.py')

const createBot = async (page: Page, name: string) => {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false, mode: 'ask',
  })
  await rosterRow(page, name).click()
  return bot.id
}

test("a card for a script's call says the call, or shows the whole script and that the agent doesn't say", async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    const name = `Script approval e2e ${Date.now()}`
    botId = await createBot(page, name)
    await api(page, 'send', { botId, text: 'go' })

    const card = page.locator('.permission-card')
    const note = card.locator('.permission-card-note')
    await expect(note).toContainText("doesn't say which action in this script")
    await expect(note).toContainText('Always allow would also cover later calls of that action.')
    await expect(card.getByText('return notes;')).toBeVisible()
    await page.screenshot({ path: test.info().outputPath('script-untold.png') })
    await card.getByRole('button', { name: 'Allow once' }).click()

    await expect(card.locator('pre.code-box-text')).toHaveText('rm old-notes.txt')
    await expect(note).toHaveCount(0)
    await expect(card.getByText('return notes;')).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath('script-told.png') })
    await card.getByRole('button', { name: 'Reject' }).click()
    await expect(page.locator('.chat-row', { hasText: 'Answered: once, reject' })).toBeVisible()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a card whose request only names a long script shows that script to its end', async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    botId = await createBot(page, `Long script e2e ${Date.now()}`)
    await api(page, 'send', { botId, text: 'run the long script' })

    const card = page.locator('.permission-card')
    await expect(card.locator('.permission-card-note')).toContainText("doesn't say which action in this script")
    await expect(card.locator('.permission-card-note')).not.toContainText("doesn't show the whole script")
    const lastLine = card.getByText('return notes;')
    await lastLine.scrollIntoViewIfNeeded()
    await expect(lastLine).toContainText('// a line of the script')
    await page.screenshot({ path: test.info().outputPath('script-long.png') })
    await card.getByRole('button', { name: 'Reject' }).click()
    await expect(page.locator('.chat-row', { hasText: 'Answered: reject' })).toBeVisible()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
