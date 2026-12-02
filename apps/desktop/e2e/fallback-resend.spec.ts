import { test, expect } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, appPage, attach, dropLoginProfile, openDetails, openPage, sandbox, signedInAccount, standInAgent } from './sandbox.ts'

// The scripted agent that fails with a usage limit while `<name>.limit` is in its folder (host/tests/fixtures/relay_agent.py).
const relayAgent = resolve(__dirname, '../../../host/tests/fixtures/relay_agent.py')

// A bot with no fallback hits its usage limit: the message waits for the reset ("Will resend at …"), which Cancel calls
// off (docs/features/agent-fallback.md, Every agent failed).
test('a message every agent rested for waits for the reset, and Cancel calls the resend off', async () => {
  const { browser, page } = await attach()
  const name = `Resend e2e ${Date.now()}`
  let botId: string | undefined
  try {
    await api(page, 'setAutoResend', { enabled: true })
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: `${fixtureCommand(relayAgent)} primary`, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    writeFileSync(join(sandbox().home, 'bots', bot.id, 'workspace', 'primary.limit'), '')
    await api(page, 'send', { botId: bot.id, text: 'Hello', clientNonce: `n-${Date.now()}` })

    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    await expect(chat.getByText(/^Will resend at /)).toBeVisible({ timeout: 30_000 })
    await page.screenshot({ path: 'test-results/fallback-resend-notice.png' })
    await chat.getByRole('button', { name: 'Cancel' }).click()
    await expect(chat.getByText('Resend cancelled')).toBeVisible()
    await expect(chat.getByText(/^Will resend at /)).toHaveCount(0)
    await expect(chat.getByRole('button', { name: 'Cancel' })).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// Settings → Computers: "Resend when the limit resets", the computer's own switch (`setAutoResend`, `hello.autoResend`).
test('Resend when the limit resets is a switch of the computer', async () => {
  const { browser, page } = await attach()
  const hello = async () => (await api<{ autoResend?: boolean }>(page, 'hello', {})).autoResend
  try {
    await api(page, 'setAutoResend', { enabled: true })
    await openPage(page, 'Computers')
    const toggle = appPage(page).getByRole('switch', { name: /Resend when the limit resets/ })
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'false')
    await expect.poll(hello).toBe(false)
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await expect.poll(hello).toBe(true)
  } finally {
    await api(page, 'setAutoResend', { enabled: true }).catch(() => {})
    await browser.close()
  }
})

// Adding a fallback offers the bot's own agent on its other logins first, labelled Suggested, with an ⓘ saying why
// (it picks up the same session, so nothing of the conversation is lost).
test("the fallback editor's + suggests the bot's own agent on its other logins first", async () => {
  const { browser, page } = await attach()
  const name = `Suggested login e2e ${Date.now()}`
  let botId: string | undefined
  let profile: string | undefined
  try {
    // The bot runs on Devin's default login; another, signed in, is the login + suggests.
    const devin = await standInAgent(page, 'devin')
    await signedInAccount(page, devin, 'E2E suggested', (made) => { profile = made })
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'devin', connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: name }).click()
    const panel = await openDetails(page, 'Settings')

    await panel.getByRole('button', { name: 'Why another login?' }).click()
    const about = page.getByRole('alertdialog', { name: 'Why another login?' })
    await expect(about).toContainText('picks up the same session')
    await about.getByRole('button', { name: 'OK' }).click()

    // The bot's agent on its other login comes first, labelled Suggested, then the other agents.
    await panel.getByRole('button', { name: 'Add fallback' }).click()
    const items = page.getByRole('menuitem')
    await expect(items.first()).toContainText(`${devin.name} (E2E suggested)`)
    await expect(items.first()).toContainText('Suggested')
    await expect(items.nth(1)).not.toContainText('Suggested')
    await page.keyboard.press('Escape')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (profile) await dropLoginProfile(page, profile).catch(() => {})
    await browser.close()
  }
})
