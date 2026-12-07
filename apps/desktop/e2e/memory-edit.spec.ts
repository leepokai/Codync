import { test, expect, type Locator, type Page } from '@playwright/test'
import { api, attach, echoBot, openDetails, rosterRow, useEnglish } from './sandbox.ts'

type Memory = { bot: { entries: { text: string }[] } }
type Note = { description: string | null; body: string | null }
const lines = async (page: Page, botId: string) => (await api<Memory>(page, 'memory', { botId })).bot.entries.map((e) => e.text)
const note = (page: Page, botId: string, file: string) => api<Note>(page, 'memoryFile', { botId, file, shared: false })

useEnglish()

test("the user adds, changes and forgets a line of the bot's memory, and writes a note", async () => {
  const { browser, page } = await attach()
  const name = `Memory edit e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, name)).id
    await rosterRow(page, name).click()
    const details = await openDetails(page, 'Memory')
    await details.getByRole('tab', { name: 'This bot', exact: true }).click()
    const layerMenu = async (item: string) => {
      await details.locator('.memory-layer-note').getByRole('button', { name: 'More', exact: true }).click()
      await page.getByRole('menuitem', { name: item, exact: true }).click()
    }
    const rowMenu = async (row: Locator, item: string) => {
      await row.getByRole('button', { name: 'More', exact: true }).click()
      await page.getByRole('menuitem', { name: item, exact: true }).click()
    }

    // Add a line from the layer's menu.
    await layerMenu('Add a line')
    const add = page.getByRole('dialog', { name: 'Add a line' })
    await add.getByRole('textbox', { name: 'One short fact' }).fill('Likes green tea')
    await add.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(add).toBeHidden()
    await expect.poll(() => lines(page, botId!)).toContain('Likes green tea')

    // Change it from its row.
    await rowMenu(details.locator('.memory-entry').filter({ hasText: 'Likes green tea' }), 'Edit')
    const change = page.getByRole('dialog', { name: 'Edit line' })
    await change.getByRole('textbox', { name: 'One short fact' }).fill('Likes oolong tea')
    await change.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(change).toBeHidden()
    await expect.poll(() => lines(page, botId!)).toContain('Likes oolong tea')
    expect(await lines(page, botId)).not.toContain('Likes green tea')

    // Forget it, once confirmed.
    await rowMenu(details.locator('.memory-entry').filter({ hasText: 'Likes oolong tea' }), 'Forget')
    const confirm = page.getByRole('alertdialog', { name: 'Forget this?' })
    await confirm.getByRole('button', { name: 'Forget', exact: true }).click()
    await expect.poll(() => lines(page, botId!)).not.toContain('Likes oolong tea')
    await expect(details.locator('.memory-entry').filter({ hasText: 'Likes oolong tea' })).toHaveCount(0)

    // A new note: name, description and body.
    await layerMenu('New note')
    const create = page.getByRole('dialog', { name: 'New note' })
    await create.getByRole('textbox', { name: 'Name', exact: true }).fill('drinks/tea.md')
    await create.getByRole('textbox', { name: 'Description', exact: true }).fill('Tea the user likes')
    await create.getByRole('textbox', { name: 'Body', exact: true }).fill('- Oolong, no sugar')
    await expect(create.getByText(/ \/ 2,000 tokens$/)).toBeVisible()
    await create.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(create).toBeHidden()
    await expect.poll(async () => (await note(page, botId!, 'drinks/tea.md')).description).toBe('Tea the user likes')
    expect((await note(page, botId, 'drinks/tea.md')).body).toContain('- Oolong, no sugar')

    // Edit it from its row: the editor opens with what it holds.
    await rowMenu(details.locator('.memory-note-row').filter({ hasText: 'drinks/tea.md' }), 'Edit')
    const edit = page.getByRole('dialog', { name: 'drinks/tea.md' })
    const body = edit.getByRole('textbox', { name: 'Body', exact: true })
    await expect(body).toHaveValue(/Oolong, no sugar/)
    await body.fill('- Oolong, no sugar\n- Green tea on Sundays')
    await edit.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(edit).toBeHidden()
    await expect.poll(async () => (await note(page, botId!, 'drinks/tea.md')).body).toContain('Green tea on Sundays')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
