import { test, expect, type Locator, type Page } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { animationsDone, api, attach, frames, setViewport, shoot, typeMessage, useEnglish, workBot } from './sandbox.ts'

// A long message in a conversation between bots folds inside its bubble: its first lines fade out above Show more,
// which unfolds it to the whole message, and Show less folds it again. The sender (work_agent.py) asks the receiver,
// long_reply_agent.py, which answers every turn with twelve paragraphs, a reply long enough to fold.
// `MESSAGE_FOLD_SHOTS=<dir>` also saves the folded and unfolded message, light and dark.

useEnglish()

const longAgent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/long_reply_agent.py')

async function shootThemes(page: Page, target: Locator, name: string) {
  const dir = process.env.MESSAGE_FOLD_SHOTS
  if (!dir) return
  for (const scheme of ['light', 'dark'] as const) {
    await page.emulateMedia({ colorScheme: scheme })
    await frames(page, 2)
    await shoot(target, join(dir, `${name}-${scheme}.png`))
  }
  await page.emulateMedia({ colorScheme: null })
}

test('a long message between bots fades out inside its bubble above Show more, unfolds whole and folds again', async () => {
  const { browser, page } = await attach()
  // Tall enough for the whole unfolded message in the side chat.
  const cdp = await page.context().newCDPSession(page)
  await setViewport(cdp, 1100, 1100)
  const stamp = Date.now()
  const bots: string[] = []
  let conversation: string | undefined
  try {
    const sender = await workBot(page, `Fold sender ${stamp}`)
    const { bot: receiver } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name: `Fold receiver ${stamp}`, backend: 'custom', command: fixtureCommand(longAgent), connectors: [], skills: [], notify: false,
    })
    bots.push(sender.id, receiver.id)
    await page.locator('.roster-row', { hasText: `Fold sender ${stamp}` }).click()
    await typeMessage(page, `MESSAGE ${receiver.id}|look at the fold`)
    const link = page.locator('.transcript .conversation-capsule')
    await expect(link).toContainText(`Fold receiver ${stamp}`, { timeout: 30_000 })
    const history = (await api<{ entries: { data: { conversation?: { id: string } } }[] }>(page, 'history', { botId: sender.id, limit: 50 })).entries
    conversation = history.find((e) => e.data.conversation)?.data.conversation?.id

    await link.click()
    const panel = page.locator('.details-panel .side-chat')
    const message = panel.locator('.message.agent', { hasText: 'Fold line 1:' }).first()
    await expect(message).toBeVisible({ timeout: 30_000 })
    const fold = message.locator('.bubble .message-fold')
    const toggle = message.locator('.bubble .message-fold-toggle')

    // Folded: inside the bubble, cut at 128px and fading out, with Show more and a chevron down.
    await expect(fold).toHaveClass(/folded/)
    await expect(toggle).toHaveText('Show more')
    await expect(toggle).toHaveAttribute('aria-expanded', 'false')
    await expect(toggle.locator('[data-symbol="chevron.down"]')).toHaveCount(1)
    expect(await fold.evaluate((el) => el.getBoundingClientRect().height)).toBeLessThanOrEqual(128)
    expect(await fold.evaluate((el) => el.scrollHeight)).toBeGreaterThan(128)
    expect(await fold.evaluate((el) => getComputedStyle(el).maskImage)).toContain('linear-gradient')
    await shootThemes(page, message, 'message-folded')

    // Unfolded: the whole message, no fade, Show less.
    await toggle.click()
    await expect(fold).not.toHaveClass(/folded/)
    await expect(toggle).toHaveText('Show less')
    await expect(toggle).toHaveAttribute('aria-expanded', 'true')
    await expect(toggle.locator('[data-symbol="chevron.up"]')).toHaveCount(1)
    await animationsDone(message)
    await expect.poll(() => fold.evaluate((el) => el.scrollHeight - el.getBoundingClientRect().height < 4)).toBe(true)
    expect(await fold.evaluate((el) => getComputedStyle(el).maskImage)).toBe('none')
    await shootThemes(page, message, 'message-unfolded')

    // Folded again.
    await toggle.click()
    await expect(fold).toHaveClass(/folded/)
    await expect(toggle).toHaveText('Show more')
    await expect.poll(() => fold.evaluate((el) => el.getBoundingClientRect().height)).toBeLessThanOrEqual(128)
  } finally {
    for (const botId of [...(conversation ? [conversation] : []), ...bots]) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})
