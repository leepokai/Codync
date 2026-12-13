import { mkdirSync, utimesSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { test, expect } from '@playwright/test'
import { api, attach, echoBot, openDetails, rosterRow, sandbox, useEnglish } from './sandbox.ts'

useEnglish()

// Notes have no cap: past the old 20-note cap the tree shows every note, topic folders included, with no warning.
test("a bot's memory lists every note, in topic folders too, with no note cap", async () => {
  const { browser, page } = await attach()
  const name = `Memory notes e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    const folder = join(sandbox().home, 'bots', botId, 'bot-memory')
    mkdirSync(join(folder, 'demo'), { recursive: true })
    // Written an hour ago: the host leaves a file alone while it may still be being written.
    const write = (file: string, text: string) => {
      writeFileSync(join(folder, file), text)
      utimesSync(join(folder, file), new Date(Date.now() - 3_600_000), new Date(Date.now() - 3_600_000))
    }
    for (let i = 1; i <= 21; i++) write(`note-${i}.md`, `Note ${i}.\n`)
    write(join('demo', 'decisions.md'), 'Chose the plain list.\n')

    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'This bot', exact: true }).click()
    // Folders come first, closed, with their note count.
    const demo = details.getByRole('button', { name: /^demo\// })
    await expect(demo).toHaveText('demo/1')
    await expect(details.getByText('decisions.md', { exact: true })).toHaveCount(0)
    await demo.click()
    await expect(details.locator('.memory-content').filter({ hasText: 'decisions.md' })).toBeVisible()
    await expect(details.locator('.memory-content').filter({ hasText: /note-\d+\.md/ })).toHaveCount(21)
    await expect(details.getByText(/note cap/)).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
