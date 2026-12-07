import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach } from './sandbox.ts'

// #779: a bot names a report it wrote as an ordinary Markdown link to its absolute path. Nothing on the computer opens
// from a chat (files reach it through send_file), so the label shows as plain text rather than a link that does nothing.
test('a Markdown link to a file on the computer reads as plain text', async () => {
  const { browser, page } = await attach()
  const name = `File link ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/file_link_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'write the report' })
    await page.locator('.roster-row', { hasText: name }).click()
    const reply = page.locator('.md-text', { hasText: 'Open report' }).last()
    await expect(reply).toBeVisible()
    await expect(reply.locator('.md-link')).toHaveCount(0)
    await expect(reply.locator('a')).toHaveCount(0)
    await expect(page.locator('.md-link', { hasText: 'the docs' }).last()).toHaveAttribute('href', 'https://codync.dev/robots.txt')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// A bare URL in the same reply linkifies like a Markdown one, its trailing punctuation staying outside the link.
test('a bare URL in a reply is a link without its trailing punctuation', async () => {
  const { browser, page } = await attach()
  const name = `Bare link ${Date.now()}`
  let botId: string | undefined
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/file_link_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await api(page, 'send', { botId, text: 'write the report' })
    await page.locator('.roster-row', { hasText: name }).click()
    const bare = page.locator('.md-link', { hasText: 'https://codync.dev/bare' }).last()
    await expect(bare).toBeVisible()
    await expect(bare).toHaveAttribute('href', 'https://codync.dev/bare')
    await expect(bare).toHaveText('https://codync.dev/bare')
    await expect(page.locator('.md-text', { hasText: 'as written' }).last()).toContainText('bare, as written.')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
