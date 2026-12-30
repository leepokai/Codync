import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { createServer } from 'node:http'
import type { AddressInfo } from 'node:net'
import { join, resolve } from 'node:path'
import type { BrowserState } from '../src/shared/models.ts'
import { api, attach, openDetails, openPage, rosterRow, shoot, typeMessage } from './sandbox.ts'
import { fixtureCommand } from './fixture-command.ts'

const PAGE = `<title>Shop</title><body style="font:28px sans-serif;margin:60px"><h1>Sign in to the shop</h1>
  <input id=n autofocus placeholder=Name style="font:inherit;padding:12px"><button style="font:inherit;padding:12px"
  onclick="if (confirm('Sign in as ' + n.value + '?')) document.body.innerHTML = stay.innerHTML">Sign in</button>
  <template id=stay><button onclick="confirm('Stay signed in?')">Stay</button></template>`

// docs/features/bot-browser.md: the real browser, which only a sandbox that was given one has (a test's host never
// downloads it): `<data>/browser/app` as crates/browser/tests/real.rs leaves it.
test('the user signs in on the page a bot asks them to, and the bot goes on', async () => {
  const { browser, page } = await attach()
  const site = createServer((_, answer) => answer.setHeader('content-type', 'text/html').end(PAGE)).listen(0, '127.0.0.1')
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

    await page.locator('[data-page="browser"]').click()
    const manager = page.locator('.browser-manager')
    await manager.getByRole('button', { name: new RegExp(name) }).click()
    await expect(manager.getByText('1 · 127.0.0.1 · Current')).toBeVisible()
    await api(page, 'browserShare', { botId: bot.id, address: new URL(url).href })
    await manager.getByRole('button', { name: 'Refresh', exact: true }).click()
    await expect(manager.getByText('2 · 127.0.0.1')).toBeVisible()
    await manager.getByRole('button', { name: 'Close tab', exact: true }).click()
    await expect(manager.getByText('2 · 127.0.0.1')).toHaveCount(0)
    await expect(manager.getByText('1 · 127.0.0.1 · Current')).toBeVisible()
    await manager.getByRole('button', { name: 'Watch', exact: true }).click()
    await expect(manager.getByRole('img', { name: 'The page in the browser' })).toBeVisible()
    await expect(manager.getByRole('textbox', { name: 'Web address' })).not.toBeEditable()
    await expect(manager.getByRole('button', { name: 'Take over' })).toBeEnabled()
    expect((await state()).open?.find((item) => item.botId === bot.id)).toMatchObject({ control: 'bot', asks: true })
    await manager.getByRole('button', { name: 'Take over' }).click()
    await expect(manager.getByRole('button', { name: 'Hand back' })).toBeVisible()
    await page.locator('[data-page="browser"]').click()
    await expect(page.locator('.sidebar')).toHaveCSS('width', '0px')
    await expect(manager.getByRole('button', { name: 'Hand back' })).toBeVisible()
    await page.locator('[data-page="browser"]').click()
    const sidebar = manager.locator('.sidebar')
    await expect(sidebar).not.toHaveCSS('width', '0px')
    await sidebar.evaluate(async (bar) => { await Promise.all(bar.getAnimations().map((a) => a.finished)) })
    await expect(manager.locator('.browser-index')).toBeVisible()
    await page.screenshot({ path: '../../host/target/manager.png' })
    await openPage(page, 'Bots')
    expect((await state()).open?.find((item) => item.botId === bot.id)).toMatchObject({ control: 'user', asks: true })

    await capsule.click()
    const view = page.getByRole('dialog')
    const picture = view.getByRole('img', { name: 'The page in the browser' })
    await expect(picture).toBeVisible()
    await expect(view.getByRole('textbox', { name: 'Web address' })).toHaveValue(`${url}/`)
    await expect(view.getByText(/^You have it/)).toBeVisible()
    await page.keyboard.type('Ann')
    await page.keyboard.press('Tab')
    await page.keyboard.press('Enter')
    await expect(view.getByText('Sign in as Ann?')).toBeVisible()
    await view.getByRole('button', { name: 'OK' }).click()
    await expect(view.getByText('Sign in as Ann?')).toBeHidden()
    // The answer's button took the keyboard, which is the page's again.
    await page.keyboard.press('Tab')
    await page.keyboard.press('Enter')
    await expect(view.getByText('Stay signed in?')).toBeVisible()
    await view.getByRole('button', { name: 'Cancel' }).click()
    await expect(view.getByText('Stay signed in?')).toBeHidden()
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
    await expect(view.getByText(`${name} is controlled elsewhere. Hand back there first or wait five minutes after leaving.`)).toBeVisible()
    await view.getByRole('button', { name: 'Close the browser' }).click()
    const confirm = page.getByRole('button', { name: 'Close all tabs', exact: true })
    await expect(confirm).toBeVisible()
    await page.screenshot({ path: '../../host/target/stopping.png', animations: 'disabled' })
    await page.getByRole('button', { name: 'Cancel', exact: true }).click()
    expect((await state()).open).toHaveLength(2)
    await view.getByRole('button', { name: 'Close the browser' }).click()
    await confirm.click()
    await expect(page.getByRole('dialog').getByText('The browser is closed.')).toBeVisible()
    await page.keyboard.press('Escape')
    await expect(capsule).toHaveCount(0)

    // Opened by the user, it is theirs at once; closed again before its first picture, it is the bot's.
    const card = (await openDetails(page, 'Computer')).locator('.outlined-card', { hasText: 'A browser of its own for this bot' })
    await page.evaluate(() => new MutationObserver((_, seen) => {
      if (!document.querySelector('.browser-view')) return
      seen.disconnect()
      requestAnimationFrame(() => document.querySelector<HTMLElement>('.browser-view [aria-label="Close"]')!.click())
    }).observe(document.body, { childList: true, subtree: true }))
    await card.getByRole('button', { name: 'Open the browser' }).click()
    await expect.poll(async () => (await state()).open?.find((open) => open.botId === bot.id)?.control).toBe('bot')
    await expect(page.locator('.browser-view')).toHaveCount(0)

    // Taken over and closed at once, before the app hears that it has it: the bot's again.
    await page.keyboard.press('Escape')
    await capsule.click()
    await expect(view.getByRole('button', { name: 'Take over' })).toBeVisible()
    await page.evaluate(() => {
      const buttons = [...document.querySelectorAll<HTMLElement>('.browser-view button')]
      buttons.find((button) => button.textContent === 'Take over')!.click()
      buttons.find((button) => button.getAttribute('aria-label') === 'Close')!.click()
    })
    await expect(page.locator('.browser-view')).toHaveCount(0)
    await expect.poll(async () => (await state()).open?.find((open) => open.botId === bot.id)?.control).toBe('bot')
  } finally {
    site.close()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a blocked private preview shares only its confirmed address in a new bot tab', async ({}, info) => {
  const { browser, page } = await attach()
  const seen: string[] = []
  const site = createServer((request, response) => {
    if (request.url?.startsWith('/demo')) seen.push([request.url, request.headers.cookie, request.headers.referer].join('|'))
    response.setHeader('X-Frame-Options', 'DENY').setHeader('Set-Cookie', 'private=1').end('Demo')
  }).listen(0, '127.0.0.1')
  const name = 'Preview ' + Date.now()
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(resolve(__dirname, '../../../host/tests/fixtures/team_agent.py')), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'updateBot', { id: bot.id, browser: true })
    const state = async () => (await api<{ browser: BrowserState }>(page, 'hello', {})).browser
    await expect.poll(async () => (await state()).setup.state).toMatch(/ready|failed/)
    test.skip((await state()).setup.state !== 'ready', 'This sandbox has no browser.')
    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
    const panel = await openDetails(page, 'Browser')
    const input = panel.getByLabel('Web address')
    const url = `http://127.0.0.1:${(site.address() as AddressInfo).port}/demo`
    await input.fill(url + '?token=signed#notes')
    await input.press('Enter')
    const sheet = panel.locator('.share-address')
    const choose = async () => {
      await panel.getByRole('button', { name: 'Share address' }).click()
      await expect(sheet.getByText(url, { exact: true })).toBeVisible()
      await sheet.getByRole('button', { name: new RegExp(name) }).click()
    }
    await choose()
    await sheet.getByRole('button', { name: 'Cancel' }).click()
    expect((await state()).open?.some((row) => row.botId === bot.id)).toBe(false)
    await choose()
    await shoot(sheet, info.outputPath('confirmation.png'))
    await sheet.getByRole('button', { name: 'Open in new tab' }).click()
    await expect(sheet.getByRole('status')).toHaveText('Opened in a new tab', { timeout: 30_000 })
    expect(seen.filter((value) => value.startsWith('/demo|'))).toEqual(['/demo||'])
    await expect(input).toHaveValue(url + '?token=signed#notes')
  } finally {
    site.close()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
