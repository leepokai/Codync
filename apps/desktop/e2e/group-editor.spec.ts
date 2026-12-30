import { test, expect, type Locator } from '@playwright/test'
import { api, attach, echoBot, rosterRow } from './sandbox.ts'

type Group = { id: string; name: string; description: string }

/** Whether the field shows all it holds, without scrolling in it. */
const isWhole = (field: Locator) => field.evaluate((el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight)

test("a group's long name and description are read whole in its editor, and its name stays one line of text", async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const long = `Release coordination for both phones and the desktop: versions, notes, screenshots and who answers what ${stamp}`
  const description = 'The release notes in every language, the pictures of each screen, and who answers on the day. '.repeat(5).trim()
  const made: string[] = []
  try {
    made.push((await echoBot(page, `Group editor e2e ${stamp}`)).id)
    const group = (await api<{ bot: Group }>(page, 'createBot', { name: long, description, kind: 'group', members: [...made] })).bot.id
    made.push(group)
    await rosterRow(page, long).click()
    const members = page.locator('.details-members')
    if (!(await members.isVisible())) await page.locator('.title-pill').click()
    await members.getByRole('button', { name: 'Add Member', exact: true }).click()

    const editor = page.locator('.group-form')
    const name = editor.getByRole('textbox', { name: 'Name', exact: true })
    await expect(name).toHaveValue(long)
    expect(await isWhole(name), 'the name').toBe(true)
    expect(await isWhole(editor.getByPlaceholder('What this group works on')), 'the description').toBe(true)

    // Each line break of a paste becomes a space. Undo takes the paste back, and the typing goes on after it.
    const paste = () => name.evaluate((el: HTMLTextAreaElement) => {
      el.focus()
      el.setSelectionRange('Release'.length, 'Release'.length)
      const clipboardData = new DataTransfer()
      clipboardData.setData('text/plain', ' notes\nand')
      el.dispatchEvent(new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }))
    })
    await paste()
    await page.evaluate(() => document.execCommand('undo'))
    await expect(name).toHaveValue(long)
    await paste()
    await page.keyboard.type(' store')
    const renamed = long.replace('Release', 'Release notes and store')
    await expect(name).toHaveValue(renamed)
    // So does each that comes in another way, and Return ends the typing.
    await name.press('ControlOrMeta+a')
    await name.press('ArrowRight')
    await page.keyboard.insertText(' for May\nand June\n')
    await expect(name).toHaveValue(`${renamed} for May and June`)
    await name.press('Enter')
    await expect(name).not.toBeFocused()
    await page.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(editor).toHaveCount(0)
    expect((await api<{ bot: Group }>(page, 'updateBot', { id: group })).bot).toMatchObject({ name: `${renamed} for May and June`, description })
  } finally {
    for (const botId of made.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
