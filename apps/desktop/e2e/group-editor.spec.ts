import { test, expect, type Locator, type Page } from '@playwright/test'
import { holdGroupBots } from './app-model.ts'
import { animationsDone, api, attach, echoBot, frames, rosterRow, setViewport, withPrefs } from './sandbox.ts'

type Group = { id: string; name: string; description: string }

/** Whether the field or the text shows all it holds, without scrolling in it. */
const isWhole = (field: Locator) => field.evaluate((el) => el.scrollWidth <= el.clientWidth && el.scrollHeight <= el.clientHeight)

/** A group's editor. */
const editorOf = (page: Page) => page.getByRole('dialog', { name: 'Group chat', exact: true })

/** New group chat, opened from the + menu. */
async function openNewGroup(page: Page) {
  await page.locator('.sidebar-header').getByRole('button', { name: 'New', exact: true }).click()
  await page.getByRole('menuitem', { name: 'New group chat' }).click()
  return page.getByRole('dialog', { name: 'New group chat', exact: true })
}

test('a new group has a row per bot, which a click picks or leaves out with no row moving, and Return makes it', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  // Only their ends tell them apart.
  const names = ['both phones', 'the desktop'].map((what) => `Release notes and announcements for ${what} ${stamp}`)
  const made: string[] = []
  try {
    for (const name of names) made.push((await echoBot(page, name)).id)
    const sheet = await openNewGroup(page)
    const field = sheet.getByRole('textbox', { name: 'Name', exact: true })
    await expect(field).toBeFocused()
    const create = sheet.getByRole('button', { name: 'Create', exact: true })
    await expect(create).toBeDisabled()

    const rows = names.map((name) => sheet.getByRole('button', { name, exact: true }))
    await animationsDone(sheet)
    const places = () => Promise.all(rows.map(async (row) => (await row.boundingBox())!.y))
    for (const [i, row] of rows.entries()) expect(await isWhole(row.getByText(names[i]!)), `${names[i]} is written out`).toBe(true)
    const before = await places()
    // The whole row is the button: its far left end, then its middle.
    await rows[0]!.click({ position: { x: 4, y: 4 } })
    await rows[1]!.click()
    for (const row of rows) await expect(row).toHaveAttribute('aria-pressed', 'true')
    await expect(field).toHaveAttribute('placeholder', names.join(', '))
    expect(await places(), 'no row moves as bots are picked').toEqual(before)
    await rows[1]!.click()
    await expect(rows[1]!).toHaveAttribute('aria-pressed', 'false')
    await expect(field).toHaveAttribute('placeholder', names[0]!)
    await rows[1]!.click()

    const room = `New group e2e ${stamp}`
    await field.fill(room)
    await field.press('Enter')
    await expect(sheet).toHaveCount(0)
    await expect(rosterRow(page, room)).toBeVisible()
    const id = (await rosterRow(page, room).getAttribute('data-roster-row'))!.split('/')[1]!
    made.push(id)
    expect((await api<{ bot: Group & { members: string[] } }>(page, 'updateBot', { id })).bot.members).toEqual(made.slice(0, 2))
  } finally {
    for (const botId of made.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("a new group's sheet is as tall as its bots, and grows down under them as another computer's come", async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const stamp = Date.now()
  const made: string[] = []
  try {
    await setViewport(cdp, 1280, 1600)
    for (const n of [1, 2, 3, 4, 5]) made.push((await echoBot(page, `Tall sheet ${n} ${stamp}`)).id)
    const { tell } = await holdGroupBots(page)
    const sheet = await openNewGroup(page)
    const rows = sheet.getByRole('button', { name: new RegExp(`^Tall sheet . ${stamp}$`) })
    await expect(rows).toHaveCount(5)
    await animationsDone(sheet)
    const showsAll = () => sheet.locator('.card-form').evaluate((el) => el.scrollHeight <= el.clientHeight)
    const at = () => sheet.evaluate((el) => ({ top: el.getBoundingClientRect().top, rows: [...el.querySelectorAll('.group-choice')].slice(0, 5).map((row) => row.getBoundingClientRect().top) }))
    const height = async () => (await sheet.boundingBox())!.height
    const [opened, short] = [await at(), await height()]
    expect(short, 'taller than for a few bots').toBeGreaterThan(560)
    expect(await showsAll(), 'every bot in sight').toBe(true)

    // They come later than the page, then one joins a bot from here, which has more to say under the rows.
    await tell([1, 2].map((n) => ({ id: `far-${n}@laptop`, name: `Far ${n}`, about: '', computer: 'laptop', online: true, cloud: false })))
    const far = sheet.getByRole('button', { name: 'Far 2', exact: true })
    await expect(far).toHaveAccessibleDescription('On laptop')
    await rows.first().click()
    await far.click()
    await expect(sheet.getByText('A bot on another computer takes part once you allow it there.')).toBeVisible()
    await frames(page, 2)
    expect(await at(), 'no row moves').toEqual(opened)
    expect(await height(), 'the sheet grows').toBeGreaterThan(short)
    expect(await showsAll(), 'every bot still in sight').toBe(true)

    // A window too low for all of them: the sheet stays inside it, and its rows scroll.
    await setViewport(cdp, 1280, 560)
    await expect.poll(() => sheet.evaluate((el) => { const { top, bottom } = el.getBoundingClientRect(); return top >= 0 && bottom <= innerHeight })).toBe(true)
    expect(await showsAll()).toBe(false)
  } finally {
    await page.reload().catch(() => {}) // Asks its computer itself again.
    for (const botId of made) await api(page, 'deleteBot', { botId }).catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})

test("a new group's sheet keeps its buttons in sight when the low window it opened in grows", async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  try {
    await setViewport(cdp, 1280, 500)
    const sheet = await openNewGroup(page)
    await animationsDone(sheet)
    for (const height of [500, 630, 900]) {
      await setViewport(cdp, 1280, height)
      await expect(sheet.getByRole('button', { name: 'Create', exact: true }), `in a window ${height} high`).toBeInViewport({ ratio: 1 })
    }
  } finally {
    await page.keyboard.press('Escape').catch(() => {})
    await cdp.send('Emulation.clearDeviceMetricsOverride').catch(() => {})
    await browser.close()
  }
})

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

    const editor = editorOf(page)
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

test("a bot of another computer that a group's editor offers is read out with its computer", async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const made: string[] = []
  try {
    made.push((await echoBot(page, `Far editor e2e ${stamp}`)).id)
    const name = `Far editor group ${stamp}`
    made.push((await api<{ bot: Group }>(page, 'createBot', { name, description: '', kind: 'group', members: [...made] })).bot.id)
    const { tell } = await holdGroupBots(page)
    const computer = `${'The laptop on the kitchen table, '.repeat(4)}at the window`
    await tell([{ id: 'far-1@laptop', name: 'Far 1', about: '', computer, online: true, cloud: false }])
    await rosterRow(page, name).click()
    const members = page.locator('.details-members')
    if (!(await members.isVisible())) await page.locator('.title-pill').click()
    await members.getByRole('button', { name: 'Add Member', exact: true }).click()

    const editor = editorOf(page)
    await editor.getByRole('button', { name: 'Add Member', exact: true }).click()
    expect(await isWhole(editor.getByText(computer, { exact: true })), "the computer's name").toBe(true)
    await expect(editor.getByRole('button', { name: 'Add Far 1', exact: true })).toHaveAccessibleDescription(`On ${computer}`)
  } finally {
    await page.reload().catch(() => {}) // Asks its computer itself again.
    for (const botId of made.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("Edit Profile in the sidebar opens a group's own editor, a hidden one's too, and a bot's settings for a bot", async ({}, info) => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  const botName = `Edit menu bot ${stamp}`
  const groupName = `Edit menu group ${stamp}`
  const restore = await withPrefs(page, { openHiddenSections: [] })
  const made: string[] = []
  const groupEditor = editorOf(page)
  const botEditor = page.locator('.bot-editor-body')
  const editProfile = async (name: string) => {
    await rosterRow(page, name).click({ button: 'right' })
    await page.getByRole('menuitem', { name: 'Edit Profile…' }).click()
  }
  try {
    const bot = (await echoBot(page, botName)).id
    made.push(bot)
    const group = (await api<{ bot: Group }>(page, 'createBot', { name: groupName, kind: 'group', members: [bot] })).bot.id
    made.push(group)

    // The bot's chat is the open one, not the group's.
    await rosterRow(page, botName).click()
    await editProfile(botName)
    await expect(botEditor).toBeVisible()
    await expect(groupEditor).toHaveCount(0)
    await page.keyboard.press('Escape')
    await expect(botEditor).toHaveCount(0)

    await editProfile(groupName)
    const name = groupEditor.getByRole('textbox', { name: 'Name', exact: true })
    await expect(name).toHaveValue(groupName)
    await expect(botEditor).toHaveCount(0)
    await page.screenshot({ path: info.outputPath('group-from-sidebar.png') })
    const renamed = `${groupName} renamed`
    await name.fill(renamed)
    await page.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(groupEditor).toHaveCount(0)
    await expect(rosterRow(page, renamed)).toHaveCount(1)
    await expect(rosterRow(page, botName)).toHaveAttribute('aria-current', 'true')

    await api(page, 'updateBot', { id: group, hidden: true })
    const hidden = page.getByRole('region', { name: 'Hidden', exact: true })
    await hidden.locator('[data-section-heading]').click()
    await animationsDone(hidden)
    await editProfile(renamed)
    await expect(name).toHaveValue(renamed)
  } finally {
    for (const botId of made.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await restore()
    await browser.close()
  }
})
