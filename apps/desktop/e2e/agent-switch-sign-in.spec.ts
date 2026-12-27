import { test, expect, type Page } from '@playwright/test'
import { addAccount, api, attach, dropLoginProfile, echoBot, loginProfileRow, openPage, signedInAccount, standInAgent, typeMessage } from './sandbox.ts'

type Entry = { id: string; data: { text?: string; connectionRequest?: { kind?: string; status?: string } } }

const signInCard = async (page: Page, botId: string) =>
  (await api<{ entries: Entry[] }>(page, 'history', { botId })).entries.find((e) => e.data.connectionRequest?.kind === 'agent')

// A new bot on a signed-out login asks to sign in before its first message; moved to a signed-in login from the
// message box's model panel, that card is cancelled and its amber dot goes, and the bot answers from the new login
// (#1118, docs/features/work.md).
test("moving a bot off a signed-out login from the model chip cancels that login's sign-in card", async () => {
  const { browser, page } = await attach()
  const name = `Switch sign-in e2e ${Date.now()}`
  const other = `Elsewhere e2e ${Date.now()}`
  const bots: string[] = []
  const profiles: string[] = []
  try {
    const devin = await standInAgent(page, 'devin')
    const signedIn = await signedInAccount(page, devin, 'E2E signed in', (id) => profiles.push(id))
    const signedOut = await addAccount(page, devin, (id) => profiles.push(id))
    const row = loginProfileRow(page, signedOut)
    await row.getByRole('button', { name: 'Rename login profile' }).click()
    await page.getByRole('textbox', { name: 'Login profile name' }).fill('E2E signed out')
    await page.getByRole('textbox', { name: 'Login profile name' }).press('Enter')
    await expect(row).toContainText('E2E signed out')

    bots.push((await echoBot(page, other)).id)
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: devin.id, loginProfile: signedOut, connectors: [], skills: [], notify: false,
    })
    bots.push(bot.id)
    const botId = bot.id
    await expect.poll(async () => (await signInCard(page, botId))?.data.connectionRequest?.status, { timeout: 15_000 }).toBe('pending')
    expect((await signInCard(page, botId))?.data.text).toBe('Needs you to sign in before your first message.')

    await openPage(page, 'Bots')
    const dot = page.locator('.roster-row', { hasText: name }).locator('[data-dot]')
    const elsewhere = () => page.locator('.roster-row', { hasText: other }).click()
    await elsewhere()
    await expect(dot).toHaveAttribute('data-dot', 'needsYou')

    // The message box's model panel moves the bot to the signed-in login.
    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    const card = chat.locator('.request-card').last()
    await expect(card).toContainText('before your first message')
    await page.locator('.composer-dock .thread-option[title="Model"]').click()
    await page.locator(`.model-picker .model-picker-agent[aria-label="${devin.name} · E2E signed in"]`).click()
    await page.locator('.model-picker').getByRole('option').first().click()
    const loginOf = async () => (await api<{ bot: { loginProfile?: string | null } }>(page, 'updateBot', { id: botId })).bot.loginProfile ?? null
    await expect.poll(loginOf).toBe(signedIn)
    await page.keyboard.press('Escape')
    await expect(card).toContainText('Cancelled')
    expect((await signInCard(page, botId))?.data.connectionRequest?.status).toBe('cancelled')
    await page.screenshot({ path: 'test-results/agent-switch-sign-in-cancelled.png' })

    await elsewhere()
    await expect(dot).toHaveCount(0)

    // The bot answers from the login it moved to.
    await page.locator('.roster-row', { hasText: name }).click()
    await typeMessage(page, 'hi')
    await expect(chat.getByText(`Devin stand-in on ${signedIn}, signed in`)).toBeVisible({ timeout: 30_000 })
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    for (const id of profiles) await dropLoginProfile(page, id).catch(() => {})
    await browser.close()
  }
})
