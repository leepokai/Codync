import { test, expect } from '@playwright/test'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openPage, useEnglish, workAgent } from './sandbox.ts'

useEnglish()

// A thread asks its bot something, and the bot's side of their conversation puts a choice card up there
// (docs/features/conversations/cards.md): the bot's chat has a copy that says whom the talk is with and takes a press alone.
// host/tests/fixtures/work_agent.py puts the card up for a question with `DECIDE`.
test("a card from a conversation shows in the bot's chat, says where it is from, and a press there answers both", async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const title = `Ship ${stamp}`
  let botId: string | undefined
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: `Cards e2e ${stamp}`, backend: 'custom', command: fixtureCommand(workAgent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: `Cards e2e ${stamp}` }).click()
    await api(page, 'send', { botId, text: `ADD ${title}|CHATQ:DECIDE may I deploy?;` })

    const copy = page.locator('.transcript .decision-card', { hasText: 'Deploy?' }).first()
    await expect(copy).toHaveCount(1, { timeout: 60_000 })
    await expect(copy.locator('.thread-line')).toHaveText(`Conversation · ${title}`)
    await expect(copy.locator('button.decision-option')).toHaveCount(2)
    await page.locator('.transcript').first().screenshot({ path: test.info().outputPath('copy.png') })

    // The bot's work says what its thread waits for.
    await expect(page.getByText("Waiting for the chat's answer").first()).toBeVisible()

    // On the page itself: no line, since it is right there, and a row for the user's own words.
    await page.locator('.transcript .conversation-capsule', { hasText: title }).last().click()
    const original = page.locator('.details-panel .decision-card', { hasText: 'Deploy?' })
    await expect(original).toHaveCount(1)
    await expect(original.locator('.thread-line')).toHaveCount(0)
    await expect(original).toBeInViewport({ ratio: 1 })
    await page.locator('.details-panel').screenshot({ path: test.info().outputPath('page.png'), animations: 'disabled' })

    await copy.getByRole('button', { name: 'Yes', exact: true }).click()
    await expect(copy.locator('button.decision-option')).toHaveCount(0)
    await expect(original.locator('button.decision-option')).toHaveCount(0)
    await expect(page.locator('.details-panel .message.agent', { hasText: 'The user chose Yes' }).last()).toBeVisible({ timeout: 30_000 })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
