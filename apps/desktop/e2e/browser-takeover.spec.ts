import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { createServer } from 'node:http'
import { test, expect } from '@playwright/test'
import { api, attach, openPage, rosterRow, shoot } from './sandbox.ts'

test('a browser request lets the user type and return control in the same conversation', async () => {
  test.skip(process.env.CODYNC_BROWSER_DOWNLOAD !== 'on', 'requires a sandbox with the real browser enabled')
  test.setTimeout(300_000)
  const { browser, page } = await attach()
  const name = 'Browser handoff ' + Date.now()
  const site = createServer((_request, response) => {
    response.writeHead(200, { 'content-type': 'text/html' })
    response.end('<input id="nickname" autofocus>')
  })
  let botId: string | undefined
  try {
    await new Promise<void>(resolve => site.listen(0, '127.0.0.1', resolve))
    const address = site.address()
    if (!address || typeof address === 'string') throw new Error('No local test site')
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(resolve(__dirname, '../../../host/tests/fixtures/team_agent.py')),
      connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    writeFileSync(join(bot.cwd, 'script.json'), JSON.stringify([
      { when: 'visit shop', calls: [
        ['browser', 'navigate', { url: 'http://127.0.0.1:' + address.port }],
        ['browser', 'ask_user', { reason: 'Enter a nickname', done: 'Done', cannot: 'Not now' }],
      ], say: 'Waiting for a nickname.' },
      { when: 'Done', say: 'Thanks for signing in.' },
    ]))
    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
    await api(page, 'updateBot', { id: botId, browser: true })
    const state = async () => (await api<{ browser: { setup: { state: string }; open: { botId: string; control: string; asks: boolean }[] } }>(page, 'hello', {})).browser
    await expect.poll(async () => (await state()).setup.state, { timeout: 220_000 }).toBe('ready')
    const call = (name: string, args: object) => api(page, 'browserCall', { botId, name, arguments: args })
    await api(page, 'send', { botId, text: 'visit shop' })
    await page.getByRole('button', { name: /Browser · 127.0.0.1 · Needs you/ }).click()
    const view = page.getByRole('dialog', { name: 'Browser' })
    await expect(view.getByRole('img', { name: 'Browser' })).toBeVisible()
    await view.getByRole('button', { name: 'Take over' }).click()
    const text = view.locator('input[type=password]')
    await shoot(view, test.info().outputPath('takeover.png'))
    await text.fill('Mika')
    await text.press('Enter')
    await expect(text).toHaveValue('')
    await view.getByRole('button', { name: 'Hand back to bots' }).click()
    await expect.poll(async () => (await state()).open.find(t => t.botId === botId)).toMatchObject({ control: 'bot', asks: false })
    expect(JSON.stringify(await call('evaluate', { script: 'document.querySelector("input").value' }))).toContain('Mika')
    await view.getByRole('button', { name: 'Stop', exact: true }).click()
    await expect(view).toHaveCount(0)
  } finally {
    site.close()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
