import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, rosterRow, typeMessage } from './sandbox.ts'

// `LOSE` runs until it is stopped, so the test chooses when the reply ends. Playwright loads specs as CommonJS here, so
// `__dirname` is defined.
const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/busy_after_stop_agent.py')

test('a press on Stop as the reply ends starts no call', async () => {
  const { browser, page } = await attach()
  const name = `Stop becomes call e2e ${Date.now()}`
  const button = page.locator('.composer .composer-send')
  const call = page.locator('.call-overlay')
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await rosterRow(page, name).click()

    for (const press of ['mouse', 'Space'] as const) {
      await typeMessage(page, 'LOSE')
      await expect(button).toHaveAccessibleName('Stop')
      if (press === 'mouse') {
        await button.hover()
        await page.mouse.down()
      } else {
        await button.focus()
        await page.keyboard.down(press)
      }
      await api(page, 'stop', { botId })
      await expect(button).toHaveAccessibleName('Call')
      if (press === 'mouse') await page.mouse.up()
      else await page.keyboard.up(press)
      await expect(call, `let go of the ${press}`).toHaveCount(0)
      // A second tap on what was Stop.
      await button.click()
      await expect(call, 'tapped again').toHaveCount(0)
      await expect(button).toBeEnabled()
    }

    // Off the button and back while held is still the press that began on Stop, let go once Call takes presses.
    await typeMessage(page, 'LOSE')
    await expect(button).toHaveAccessibleName('Stop')
    await button.hover()
    await page.mouse.down()
    await api(page, 'stop', { botId })
    await expect(button).toHaveAccessibleName('Call')
    const isCallSince = await page.evaluate(() => performance.now())
    await rosterRow(page, name).hover()
    await button.hover()
    await page.waitForFunction((since) => performance.now() - since > 600, isCallSince)
    await page.mouse.up()
    await expect(call, 'dragged off and back').toHaveCount(0)
    await expect(button).toBeEnabled()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
