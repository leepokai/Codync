import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// #1012: an agent starts a dev server and returns its address as plain text. The address is a link, and its menu picks
// where it opens: Codync's Browser tab beside the chat, or the system browser a click goes to.
test('a bare address in a reply is a link, opening Codync’s Browser tab or the system browser', async () => {
  const { browser, page } = await attach()
  const name = `Bare link ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/bare_link_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'start the preview' })
    await page.locator('.roster-row', { hasText: name }).click()

    const reply = page.locator('.md-text', { hasText: 'Preview running' }).last()
    await expect(reply).toBeVisible()
    // The sentence's full stop stays text, outside the link.
    const link = reply.locator('.md-link')
    await expect(link).toHaveCount(1)
    await expect(link).toHaveText('http://localhost:18186')
    await expect(link).toHaveAttribute('href', 'http://localhost:18186')
    await expect(reply).toHaveText('Preview running at http://localhost:18186.')

    // Its menu picks the destination: the panel's Browser tab, or the system browser.
    await link.click({ button: 'right' })
    await expect(page.getByText('Open in Codync')).toBeVisible()
    await expect(page.getByText('Open in external browser')).toBeVisible()
    await page.getByText('Open in Codync').click()
    const panel = page.locator('.details-panel')
    await expect(panel).toBeVisible()
    await expect(panel.locator('.browser-address')).toHaveValue('http://localhost:18186')
    await expect(panel.locator('.browser-frame')).toHaveAttribute('src', 'http://localhost:18186')
    // Nothing serves 18186, and the frame gives no failure of its own, so the way out is always there.
    await expect(panel.getByText('If the page stays blank, some sites refuse to show inside Codync.')).toBeVisible()
    await expect(panel.getByText('Open in external browser')).toBeVisible()

    // A plain click goes to the system browser: the app's own page never navigates away from the chat.
    const at = page.url()
    await link.click()
    await expect(page.locator('.md-text', { hasText: 'Preview running' }).last()).toBeVisible()
    expect(page.url()).toBe(at)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
