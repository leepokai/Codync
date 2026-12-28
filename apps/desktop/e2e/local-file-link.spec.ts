import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, keepPrefs, openDetails, taskRow, workBot } from './sandbox.ts'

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

// A web address the bot writes out bare is a link too, without the full stop that ends its sentence; its menu opens it
// in a Browser tab beside the chat (through `previewAddress`, as a typed address) or in the system browser.
test('a bare web address in a reply is a link that opens beside the chat', async () => {
  const { browser, page } = await attach()
  // Open in Codync adds a Browser tab to the panel's layout, which the sandbox keeps for the specs after this one.
  const restore = await keepPrefs(page, ['panelLayout'])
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
    const address = 'https://codync.dev/robots.txt?via=bare'
    const reply = page.locator('.md-text', { hasText: 'Or straight to' }).last()
    await expect(reply).toHaveText(`Or straight to ${address}.`)
    const link = reply.locator('.md-link')
    await expect(link).toHaveCount(1)
    await expect(link).toHaveText(address)
    await expect(link).toHaveAttribute('href', address)

    await link.click({ button: 'right' })
    await expect(page.getByRole('menuitem', { name: 'Open in browser' })).toBeVisible()
    await expect(page.getByRole('menuitem', { name: 'Copy link' })).toBeVisible()
    await page.getByRole('menuitem', { name: 'Open in Codync' }).click()
    await expect(page.locator('.browser-address')).toHaveValue(address)
    await expect(page.locator('.browser-frame')).toHaveAttribute('src', address)
  } finally {
    await restore()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// A group's panel has no Browser: Open in Codync on a member's reply there opens the member's own chat, with the page
// in a Browser tab beside it.
test('a bare web address in a group opens beside the chat of the member that wrote it', async () => {
  const { browser, page } = await attach()
  const restore = await keepPrefs(page, ['panelLayout'])
  const stamp = Date.now()
  const name = `Bare member ${stamp}`
  const ids: string[] = []
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/file_link_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    ids.push(bot.id)
    const { bot: group } = await api<{ bot: { id: string } }>(page, 'createBot', { name: `Bare room ${stamp}`, kind: 'group', members: [bot.id] })
    ids.push(group.id)
    await page.locator('.roster-row', { hasText: `Bare room ${stamp}` }).click()
    await api(page, 'send', { botId: group.id, text: 'write the report' })
    const address = 'https://codync.dev/robots.txt?via=bare'
    const link = page.locator('.md-text', { hasText: 'Or straight to' }).last().locator('.md-link')
    await expect(link).toHaveText(address)
    await link.click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Open in Codync' }).click()
    await expect(page.locator('.title-pill')).toContainText(name)
    await expect(page.locator('.browser-address')).toHaveValue(address)
  } finally {
    await restore()
    for (const botId of ids.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// In a thread the link opens in a Browser tab of the panel the thread is a tab of, its address kept for that panel's bot
// (a thread's replies are signed with the thread's own id).
test('a bare web address in a thread opens in a Browser tab of its panel', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const restore = await keepPrefs(page, ['panelLayout'])
  const name = `Bare thread ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'ADD Quick look|nothing to wait for' })
    await expect.poll(async () => (await api<{ bot: { work: { title: string; status: string }[] } }>(page, 'updateBot', { id: botId })).bot.work
      .find((t) => t.title === 'Quick look')?.status, { timeout: 30_000 }).toBe('done')
    const details = await openDetails(page, 'Details')
    await taskRow(details, 'Quick look').locator('.work-row-open').click()
    const thread = details.locator('.thread-chat')
    const box = thread.getByRole('textbox', { name: 'Message this thread' })
    const address = 'https://codync.dev/robots.txt?via=thread'
    await box.fill(`see ${address}`)
    await box.press('Enter')
    // The thread answers each message `Thread <the message>: <notes>`.
    const link = thread.locator('.md-text', { hasText: 'Thread see' }).last().locator('.md-link')
    await expect(link).toHaveText(address, { timeout: 30_000 })
    await link.click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Open in Codync' }).click()
    await expect(details.locator('.browser-address')).toHaveValue(address)
  } finally {
    await restore()
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
