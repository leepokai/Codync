import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { join, resolve } from 'node:path'
import type { BrowserState } from '../src/shared/models.ts'
import { api, attach, openPage, rosterRow, typeMessage } from './sandbox.ts'
import { fixtureCommand } from './fixture-command.ts'

const PAGE = `<title>Shop</title><body style="font:28px sans-serif;margin:60px"><h1>Sign in to the shop</h1>
  <input id=n autofocus placeholder=Name style="font:inherit;padding:12px"><button style="font:inherit;padding:12px"
  onclick="if (confirm('Sign in as ' + n.value + '?')) document.body.innerHTML = '<a href=/offer target=_blank>Offer</a>'">Sign in</button>`
/** A tab that asks before it has shown anything. */
const OFFER = `<title>Offer</title><script>confirm('Take the offer?')</script>`

// docs/plans/bot-browser.md: the real browser, which only a sandbox that was given one has (a test's host never
// downloads it): `<data>/browser/app` as crates/browser/tests/real.rs leaves it.
test('the user signs in on the page a bot asks them to, and the bot goes on', async () => {
  const { browser, page } = await attach()
  const site = createServer((request, answer) => answer.setHeader('content-type', 'text/html').end(request.url === '/offer' ? OFFER : PAGE)).listen(0, '127.0.0.1')
  const name = `Shopper ${Date.now() % 1e6}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string; cwd: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(resolve(__dirname, '../../../host/tests/fixtures/team_agent.py')), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'updateBot', { id: bot.id, browser: true })
    const state = async () => (await api<{ browser: BrowserState }>(page, 'hello', {})).browser
    await expect.poll(async () => (await state()).setup.state).toMatch(/ready|failed/)
    test.skip((await state()).setup.state !== 'ready', 'This sandbox has no browser.')
    const url = `http://127.0.0.1:${(site.address() as AddressInfo).port}`
    writeFileSync(join(bot.cwd, 'script.json'), JSON.stringify([
      { when: 'soup', say: 'The shop needs you to sign in.', calls: [['browser', 'navigate', { url }], ['browser', 'ask_user', { reason: 'Please sign in to the shop.', done: 'Done', cannot: 'Not now' }]] },
      { when: 'Done', say: 'Signed in. Ordering now.', calls: [['browser', 'read', {}]] },
      { when: 'aside', say: 'Looking there too.', calls: [['browser', 'navigate', { url }]] },
    ]))
    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
    await typeMessage(page, 'Order soup')
    await page.keyboard.press('Enter')
    const capsule = page.locator('[data-browser-capsule]')
    await expect(capsule).toContainText('127.0.0.1 · Needs you')

    await capsule.click()
    const view = page.getByRole('dialog')
    const picture = view.getByRole('img', { name: 'The page in the browser' })
    await expect(picture).toBeVisible()
    await expect(view.getByRole('textbox', { name: 'Web address' })).toHaveValue(`${url}/`)
    await view.getByRole('button', { name: 'Take over' }).click()
    await expect(view.getByText(/^You have it/)).toBeVisible()
    await page.keyboard.type('Ann')
    await page.keyboard.press('Tab')
    await page.keyboard.press('Enter')
    await expect(view.getByText('Sign in as Ann?')).toBeVisible()
    await view.getByRole('button', { name: 'OK' }).click()
    await expect(view.getByText('Sign in as Ann?')).toBeHidden()
    // Behind the question of a tab with no picture yet, the page before it is gone.
    await page.keyboard.press('Tab')
    await page.keyboard.press('Enter')
    await expect(view.getByText('Take the offer?')).toBeVisible()
    await expect(picture).toHaveCount(0)
    await view.getByRole('button', { name: 'OK' }).click()
    await expect(picture).toBeVisible()
    await view.getByRole('button', { name: 'Hand back' }).click()
    await view.getByRole('button', { name: 'Close', exact: true }).click()

    await expect(page.getByText('Signed in. Ordering now.').last()).toBeVisible()
    await expect(capsule).not.toContainText('Needs you')
    await capsule.click()

    // Taken over in a thread of the bot, it is the user's there.
    await api(page, 'startThread', { botId, text: 'Look aside' })
    const inThread = async () => (await state()).open?.find((open) => open.botId !== bot.id)
    await expect.poll(inThread).toBeTruthy()
    await api(page, 'browserControl', { botId: (await inThread())!.botId, take: true })
    await expect(view.getByText(`You have it in another chat of ${name}. Take over to use it here.`)).toBeVisible()
    await view.getByRole('button', { name: 'Close the browser' }).click()
    await expect(page.getByRole('dialog').getByText('The browser is closed.')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(capsule).toHaveCount(0)
  } finally {
    site.close()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
