import { test, expect, type Page } from '@playwright/test'
import { api, attach, echoBot, openDetails, rosterRow, useEnglish } from './sandbox.ts'

type File = { content: string | null }
const content = async (page: Page, botId: string, file: string) => (await api<File>(page, 'memoryFile', { botId, file, shared: false })).content

useEnglish()

test("the user edits the bot's MEMORY.md in place, writes a note, and edits, renames and deletes it", async () => {
  const { browser, page } = await attach()
  const name = `Memory edit e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'This bot', exact: true }).click()
    const main = () => content(page, botId!, 'MEMORY.md')
    const field = details.getByRole('textbox', { name: 'MEMORY.md', exact: true })
    const hint = details.getByText('Lines you delete are forgotten: neither the bot nor dreaming writes them back.')

    // Tapping the text edits the whole file in the card; ⌘S / Ctrl+S saves.
    await details.getByText('Nothing yet. What this bot learns about the work shows up here.').click()
    await expect(hint).toBeVisible()
    await field.fill('## drinks\n- Likes green tea → drinks/tea.md')
    await field.press('ControlOrMeta+s')
    await expect(field).toBeHidden()
    await expect.poll(main).toContain('Likes green tea')

    // A draft outlives a look at another tab; Escape gives it up.
    await details.getByRole('button', { name: 'Edit', exact: true }).click()
    await field.fill('thrown away')
    await details.getByRole('tab', { name: 'About you', exact: true }).click()
    await details.getByRole('tab', { name: 'This bot', exact: true }).click()
    await expect(field).toHaveValue('thrown away')
    await field.focus()
    await field.press('Escape')
    await expect(field).toBeHidden()
    await expect(details.getByText('Likes green tea')).toBeVisible()
    expect(await main()).not.toContain('thrown away')

    // A new note: name, description and body.
    await details.getByRole('button', { name: 'New note', exact: true }).click()
    const create = page.getByRole('dialog', { name: 'New note' })
    await create.getByRole('textbox', { name: 'Name', exact: true }).fill('drinks/tea.md')
    await create.getByRole('textbox', { name: 'Description', exact: true }).fill('Tea the user likes')
    await create.getByRole('textbox', { name: 'Body', exact: true }).fill('- Oolong, no sugar')
    await expect(create.getByText(/ \/ 2,000 tokens$/)).toBeVisible()
    await create.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(create).toBeHidden()
    await expect.poll(() => content(page, botId!, 'drinks/tea.md')).toContain('- Oolong, no sugar')

    // The line's pointer opens the note, whole; tapping its text edits it, and Escape leaves the sheet open.
    await details.getByRole('button', { name: '→ drinks/tea.md' }).click()
    const note = page.getByRole('dialog', { name: 'tea.md' })
    await expect(note.getByText('description: Tea the user likes')).toBeVisible()
    await note.getByText('- Oolong, no sugar').click()
    const raw = note.getByRole('textbox')
    await raw.press('Escape')
    await expect(raw).toBeHidden()
    await expect(note).toBeVisible()
    await note.getByText('- Oolong, no sugar').click()
    await raw.fill(`${await raw.inputValue()}- Green tea on Sundays\n`)
    await note.getByRole('button', { name: 'Save', exact: true }).click()
    await expect.poll(() => content(page, botId!, 'drinks/tea.md')).toContain('Green tea on Sundays')
    await page.keyboard.press('Escape')
    await expect(note).toBeHidden()

    // In its folder, a right-click renames it, then deletes it.
    await details.getByRole('button', { name: /^drinks\// }).click()
    const row = (file: string) => details.locator('.memory-note-row').filter({ hasText: file })
    await row('tea.md').getByText('tea.md', { exact: true }).click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Rename', exact: true }).click()
    const rename = page.getByRole('alertdialog', { name: 'Rename' })
    await rename.getByRole('textbox', { name: 'Name' }).fill('drinks/oolong.md')
    await rename.getByRole('button', { name: 'Rename', exact: true }).click()
    await expect.poll(() => content(page, botId!, 'drinks/oolong.md')).toContain('Oolong')
    await row('oolong.md').getByText('oolong.md', { exact: true }).click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Delete', exact: true }).click()
    await page.getByRole('alertdialog', { name: 'Delete this note?' }).getByRole('button', { name: 'Delete', exact: true }).click()
    await expect.poll(() => content(page, botId!, 'drinks/oolong.md')).toBeNull()
    await expect(row('oolong.md')).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test('a note past the recommended size, or without a description, saves with a warning', async () => {
  const { browser, page } = await attach()
  const name = `Memory warn e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'This bot', exact: true }).click()

    // About 2,500 tokens: saved, and the layer says it is over the recommended size.
    const body = '- The deploy checklist runs every step in order.\n'.repeat(200)
    await details.getByRole('button', { name: 'New note', exact: true }).click()
    const create = page.getByRole('dialog', { name: 'New note' })
    await create.getByRole('textbox', { name: 'Name', exact: true }).fill('ops/deploy.md')
    await create.getByRole('textbox', { name: 'Description', exact: true }).fill('How deploys run')
    await create.getByRole('textbox', { name: 'Body', exact: true }).fill(body)
    await create.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(create).toBeHidden()
    await expect(details.getByText('Saved. This note is over 2,000 tokens.')).toBeVisible()
    await expect.poll(() => content(page, botId!, 'ops/deploy.md')).toContain('deploy checklist')

    // Its text rewritten without the frontmatter: saved, with the missing description named.
    await details.getByRole('button', { name: /^ops\// }).click()
    await expect(details.locator('.memory-note-row').filter({ hasText: 'deploy.md' })).toContainText(/tokens, over the recommended 2000/)
    await details.locator('.memory-note-row').filter({ hasText: 'deploy.md' }).getByText('deploy.md', { exact: true }).click()
    const note = page.getByRole('dialog', { name: 'deploy.md' })
    await note.getByText('- The deploy checklist runs every step in order.').first().click()
    await note.getByRole('textbox').fill('- Deploys go out on Tuesdays\n')
    await note.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(note.getByText('Saved. This note has no description: add one saying when to read it.')).toBeVisible()
    await expect.poll(() => content(page, botId!, 'ops/deploy.md')).toBe('- Deploys go out on Tuesdays\n')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
