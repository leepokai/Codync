import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { animationsDone, api, attach, jsonLines, rosterRow, typeMessage } from './sandbox.ts'

// A scripted agent that, told to stop, still thinks, writes, plans, runs a command and at last asks for an approval. It
// logs the answer to that to `responses.jsonl` in the bot's folder and ends its turn once `end-now` is there
// (host/tests/fixtures/winding_down_agent.py). Playwright loads specs as CommonJS here, so `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/winding_down_agent.py')

test('nothing a stopped bot still says or asks for comes into its chat', async () => {
  const { browser, page } = await attach()
  const name = `Stop late e2e ${Date.now()}`
  const chat = page.locator('.transcript')
  const replies = chat.locator('.message.agent')
  const stop = page.locator('.composer').getByRole('button', { name: 'Stop', exact: true })
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await rosterRow(page, name).click()
    await typeMessage(page, 'HOLD')
    // Its words show as its reply once the turn has ended, so never for a stopped one.
    await expect(chat).toContainText('Writing a reply…', { timeout: 20_000 })

    await stop.click()
    // It asks last, so all it said before has come to the host by then. Nobody was asked: a card would wait for a press.
    await expect.poll(() => jsonLines(join(bot.cwd, 'responses.jsonl')).length, { timeout: 8_000 }).toBe(1)
    writeFileSync(join(bot.cwd, 'end-now'), '')
    await expect(chat).toContainText('Stopped.')
    await expect(stop).toHaveCount(0)
    await expect(replies).toHaveCount(0)
    await expect(chat.locator('.permission-card')).toHaveCount(0)
    await expect(rosterRow(page, name)).not.toContainText('Needs approval')
    await animationsDone(chat)
    await page.screenshot({ path: test.info().outputPath('stop-late.png') })

    await typeMessage(page, 'and now?')
    await expect(replies).toHaveText([/Got it/], { timeout: 30_000 })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
