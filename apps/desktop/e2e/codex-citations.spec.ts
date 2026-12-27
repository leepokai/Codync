import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// #782: Codex's models cite web pages with private-use markers and ids of the session's own. A reply and a message sent
// through send_message show a link to the page the search found, and nothing of a citation whose page isn't known.
test("Codex's web citations read as links in a reply and a sent message", async () => {
  test.skip(process.platform === 'win32', 'the scripted Codex is started by its #! line')
  const { browser, page } = await attach()
  const name = `Citations ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/citing_codex.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const cited = page.locator('.bubble.agent', { hasText: 'Fact one.' })
    for (const [at, text] of ['write it', 'send it'].entries()) {
      await api(page, 'send', { botId, text })
      await expect(cited).toHaveCount(at + 1)
      await expect(cited.nth(at)).toHaveText('Fact one. (example.com) Fact two.')
      await expect(cited.nth(at).locator('.md-link')).toHaveAttribute('href', 'https://example.com/report')
    }
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
