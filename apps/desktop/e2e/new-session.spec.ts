import { test, expect } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { api, attach, echoBot } from './sandbox.ts'

// `/new` and the bot menu's New session are one feature: both start the agent on a fresh session and leave a divider
// in the chat, with the messages above it still there. The menu asks first; a group has none.
test("/new and the bot menu's New session start a fresh session under a divider; Cancel keeps the session; a group has none", async () => {
  const { browser, page } = await attach()
  const name = `New session e2e ${Date.now()}`
  let cwd = ''
  // The scripted agent logs each session it opens to calls.jsonl in the bot's own folder.
  const opened = () => readFileSync(join(cwd, 'calls.jsonl'), 'utf8').split('\n').filter((l) => l.includes('"session/new"')).length
  let botId: string | undefined
  let groupId: string | undefined
  const field = page.locator('.composer .composer-input')
  const dividers = page.locator('.transcript .session-divider')
  const typed = async () => {
    const { entries } = await api<{ entries: { kind: string }[] }>(page, 'history', { botId })
    return entries.filter((e) => e.kind === 'user').length
  }
  // A session's first answer repeats the bot's instructions, so the messages are words those never hold.
  const answered = async (text: string) => {
    await api(page, 'send', { botId, text })
    await expect(page.locator('.message.agent', { hasText: text })).toBeVisible({ timeout: 20_000 })
  }
  try {
    ;({ id: botId, cwd } = await echoBot(page, name))
    const row = page.locator('.roster-row', { hasText: name })
    await row.click()
    await answered('ns-one')
    expect(opened()).toBe(1)

    // Listed with the other built-in commands; sent alone it runs, with no confirm, and sends no message.
    await field.fill('/ne')
    await expect(page.getByRole('listbox', { name: 'Commands' }).getByRole('option')).toContainText(['New session'])
    await field.fill('/new')
    await field.press('Enter')
    await expect(field).toHaveAttribute('data-value', '')
    await expect(dividers).toHaveCount(1)
    await expect(dividers.first()).toContainText('New session')
    await expect(page.getByRole('alertdialog')).toHaveCount(0)
    expect(await typed(), 'no message sent').toBe(1)
    await answered('ns-two')
    expect(opened(), 'the next turn runs in a session of its own').toBe(2)

    // The menu's New session asks first: Cancel keeps the session.
    const dialog = page.getByRole('alertdialog').filter({ hasText: 'Start a new session?' })
    const ask = async (answer: string) => {
      await row.click({ button: 'right' })
      await page.getByRole('menuitem', { name: 'New session' }).click()
      await dialog.getByRole('button', { name: answer }).click()
      await expect(dialog).toHaveCount(0)
    }
    await ask('Cancel')
    await answered('ns-three')
    expect(opened(), 'cancelled, the session goes on').toBe(2)
    await expect(dividers).toHaveCount(1)

    await ask('New session')
    await expect(dividers).toHaveCount(2)
    await answered('ns-four')
    expect(opened(), 'confirmed, the next turn runs in a session of its own').toBe(3)
    await expect(page.locator('.message.agent', { hasText: 'ns-one' })).toBeVisible()

    // A group has no agent session of its own.
    const group = `New session group ${Date.now()}`
    groupId = (await api<{ bot: { id: string } }>(page, 'createBot', { name: group, kind: 'group', members: [botId] })).bot.id
    await page.locator('.roster-row', { hasText: group }).click({ button: 'right' })
    await expect(page.getByRole('menuitem', { name: 'Copy conversation ID' })).toBeVisible()
    await expect(page.getByRole('menuitem', { name: 'New session' })).toHaveCount(0)
    await page.keyboard.press('Escape')
  } finally {
    if (groupId) await api(page, 'deleteBot', { botId: groupId }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
