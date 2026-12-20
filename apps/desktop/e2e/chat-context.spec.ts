import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openPage, typeMessage, useEnglish, withPrefs, workBot } from './sandbox.ts'

useEnglish()

// A scripted agent that reports the context use a message names (host/tests/fixtures/instructions_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/instructions_agent.py')

test("a chat's header shows how full the conversation is, and Context opens without a model turn", async ({}, info) => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const name = `Context e2e ${stamp}`
  const threadName = `Thread context e2e ${stamp}`
  const task = 'Fill the window'
  const bots: string[] = []
  const restore = await withPrefs(page, { listHidden: false, threadsGroup: 'bot' })
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: `${fixtureCommand(agent)} reporting`, connectors: [], skills: [], notify: false,
    })
    bots.push(bot.id)
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, 'USAGE 176000 SIZE 200000')
    const header = page.getByTestId('chat-usage')
    await expect(header).toHaveText('88%', { timeout: 30_000 })
    await header.click()
    const sheet = page.getByRole('dialog', { name: 'Context' })
    await expect(sheet.getByTestId('chat-usage-context')).toContainText('88% full')
    await expect(sheet.getByTestId('chat-usage-context')).toContainText('176k of 200k tokens')
    await expect(sheet.getByTestId('chat-usage-cache')).toBeVisible()
    await page.screenshot({ path: info.outputPath('chat-context-sheet.png') })
    await page.keyboard.press('Escape')
    await expect(sheet).toHaveCount(0)

    const field = page.locator('.composer .composer-input')
    await field.fill('/codync-context')
    await field.press('Enter')
    await expect(page.getByRole('dialog', { name: 'Context' })).toBeVisible()
    await page.keyboard.press('Escape')

    const threadBot = await workBot(page, threadName)
    bots.push(threadBot.id)
    await api(page, 'send', { botId: threadBot.id, text: `ADD ${task}|CONTEXT:176000/200000` })
    const work = async () => (await api<{ bot: { work: { title: string; status: string }[] } }>(page, 'updateBot', { id: threadBot.id })).bot.work
    await expect.poll(async () => (await work()).find((t) => t.title === task)?.status, { timeout: 60_000 }).toBe('done')
    await openPage(page, 'Threads')
    await page.getByRole('group', { name: threadName }).locator(`[data-thread-row="${task}"]`).click()
    const occupancy = page.getByTestId('thread-context')
    await expect(occupancy).toHaveText('88%')
    await occupancy.click()
    await expect(page.getByRole('dialog', { name: 'Context' }).getByTestId('chat-usage-context')).toContainText('88% full')
    await page.keyboard.press('Escape')
  } finally {
    await restore().catch(() => {})
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
