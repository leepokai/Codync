import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { animationsDone, api, attach, rosterRow, setViewport } from './sandbox.ts'

// A scripted agent that asks for a command it describes, one that fails, one it says nothing about and a change
// (host/tests/fixtures/request_rows_agent.py).
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/request_rows_agent.py')

test('answered requests in a row are one line that says what ran, and each opens to its command once', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  let botId: string | undefined
  try {
    await setViewport(cdp, 900, 900)
    const name = `Request rows e2e ${Date.now()}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false, mode: 'ask',
    })
    botId = bot.id
    await rosterRow(page, name).click()
    await api(page, 'send', { botId, text: 'go' })

    const card = page.locator('.permission-card')
    const answer = async (shows: string, option: string) => {
      await expect(card).toContainText(shows)
      await card.getByRole('button', { name: option }).click()
    }
    await answer('npm test -- --shard 1/2', 'Allow')
    await answer('Agent’s note: Upload the sample build', 'Allow')
    await answer('tail -n 80', 'Reject')
    await answer('/srv/harbor-app/docs/notes.md', 'Allow')
    await expect(page.locator('.chat-row', { hasText: 'All done.' })).toBeVisible()

    const run = page.locator('.request-line')
    await expect(run).toHaveText(['Used 3 tools1 failed1 denied'])
    await run.click()
    const rows = page.locator('.request-run-list .request-line')
    // Allowed once and done says no more; the command without the agent's words reads short.
    await expect(rows).toHaveText(['Run the sample tests', 'Upload the sample buildFailed', 'tail -n 80 relay.logDenied', 'Edit notes.md+2−1'])
    await animationsDone(page.locator('.reveal'))
    await page.screenshot({ path: test.info().outputPath('rows.png') })

    const starts = await rows.locator('.request-line-words').evaluateAll((words) => words.map((w) => Math.round(w.getBoundingClientRect().left)))
    expect(new Set(starts).size, 'the words line up whatever their mark').toBe(1)
    await rows.nth(0).click()
    const detail = page.locator('.request-detail')
    await expect(detail.getByText('npm test -- --shard 1/2')).toHaveCount(1)
    await expect(detail).toContainText('Allowed · ')
    await expect(detail.getByText('12 tests passed')).toBeHidden()
    await detail.getByRole('button', { name: 'Details' }).click()
    await expect(detail.getByText('12 tests passed')).toBeVisible()
    await expect(detail.getByText('timeout')).toBeVisible()
    await rows.nth(0).click()
    // Why it failed shows at once.
    await rows.nth(1).click()
    await expect(page.locator('.request-detail').getByText('refused the connection')).toBeVisible()
    await animationsDone(page.locator('.reveal'))
    await page.screenshot({ path: test.info().outputPath('failed.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})
