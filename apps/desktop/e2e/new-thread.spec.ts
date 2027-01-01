import { test, expect } from '@playwright/test'
import { mkdtempSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { api, attach, freezeHost, holdTask, openPage, rosterRow, setPref, withPrefs, workBot } from './sandbox.ts'

// The page a thread starts from while its thread is on its way (docs/design/ui-conventions/new-thread.md#on-the-desktop):
// the host is frozen after Send, so the answer comes when the test lets it.
test('a + while a new thread is on its way leaves its page: it says why the thread did not start, and what is added meanwhile waits for the next one', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const restorePrefs = await withPrefs(page, { lastNewThread: null, threadsGroup: 'bot', foldedThreadSections: [] })
  const name = `On its way e2e ${Date.now()}`
  const gone = mkdtempSync(join(tmpdir(), 'codync-e2e-gone-'))
  const start = page.locator('.new-thread')
  const chip = (file: string) => start.getByRole('button', { name: `Remove ${file}` })
  const wrong = page.getByRole('alertdialog', { name: 'Something went wrong' })
  let botId: string | undefined
  let thaw: (() => void) | undefined
  try {
    botId = (await workBot(page, name)).id
    const ref = { computerId: (await rosterRow(page, name).getAttribute('data-roster-row'))!.replace(`/${botId}`, ''), botId }
    const heading = start.getByRole('heading', { name: `New thread with ${name}` })
    const box = start.getByRole('textbox')
    const send = start.getByRole('button', { name: 'Send', exact: true })
    const plus = page.locator('.sidebar-header').getByRole('button', { name: 'New thread', exact: true })
    const drop = async (file: string) => {
      await start.locator('.composer').evaluate((composer, name) => {
        const dataTransfer = new DataTransfer()
        dataTransfer.items.add(new File([name], name, { type: 'text/plain' }))
        composer.dispatchEvent(new DragEvent('drop', { bubbles: true, cancelable: true, dataTransfer }))
      }, file)
      await expect(chip(file)).toBeVisible()
    }
    /** Opens the page with the bot, as the last thread left it. */
    const open = async (setup: object) => {
      await setPref(page, 'lastNewThread', { ref, setup })
      await plus.click()
      await expect(heading).toBeVisible()
    }

    // Refused: its folder went away.
    await openPage(page, 'Threads')
    await open({ cwd: gone })
    await box.fill('Tidy the notes')
    rmSync(gone, { recursive: true })
    thaw = freezeHost()
    await box.press('Enter')
    await plus.click()
    await expect(send).toBeDisabled()
    thaw()
    await expect(start.getByRole('alert')).toBeVisible()
    await expect(box).toHaveAttribute('data-value', 'Tidy the notes')
    await expect(send).toBeEnabled()

    // Refused once its page was left: the app says it.
    thaw = freezeHost()
    await box.press('Enter')
    await expect(send).toBeDisabled()
    await openPage(page, 'Bots')
    await expect(start).toHaveCount(0)
    thaw()
    await wrong.getByRole('button', { name: 'OK', exact: true }).click()
    await openPage(page, 'Threads')
    await expect(box).toHaveAttribute('data-value', 'Tidy the notes')

    // Started: the words and the file it went with leave the box, those added since stay in it.
    await open({})
    await expect(start.getByRole('alert')).toHaveCount(0)
    await drop('sent.txt')
    thaw = freezeHost()
    await box.press('Enter')
    await plus.click()
    await expect(send).toBeDisabled()
    await box.press('End')
    await page.keyboard.type(' and then the drafts')
    await drop('later.txt')
    thaw()
    await expect(start).toHaveCount(0)
    await expect(page.locator('.thread-chat')).toContainText('Tidy the notes')
    await open({})
    await expect(box).toHaveAttribute('data-value', 'and then the drafts')
    await expect(chip('later.txt')).toBeVisible()
    await expect(chip('sent.txt')).toHaveCount(0)

    // Sent from the + beside the bot's name: the header's leaves that page too, though alone it would open as the last thread was, with No bot.
    await setPref(page, 'lastNewThread', { ref: { ...ref, botId: '' }, setup: {} })
    await plus.click()
    await expect(heading).toHaveCount(0)
    const group = page.locator('aside.sidebar').getByRole('group', { name, exact: true })
    await group.locator('.thread-section-toggle').hover()
    await group.getByRole('button', { name: 'New thread', exact: true }).click()
    await expect(heading).toBeVisible()
    thaw = freezeHost()
    await box.press('Enter')
    await plus.click()
    await expect(send).toBeDisabled()
    await expect(heading).toBeVisible()
    thaw()
    await expect(page.locator('.thread-chat')).toContainText('and then the drafts')
  } finally {
    thaw?.()
    // A new thread's files are kept whoever it is with.
    for (const file of ['sent.txt', 'later.txt']) if (await chip(file).isVisible()) await chip(file).click()
    await restorePrefs()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    rmSync(gone, { recursive: true, force: true })
    await browser.close()
  }
})

// A workflow's chat starts its thread on a page of its own (WorkflowChat).
test("while a workflow's first message is on its way, a + on the Threads page opens that page as ever", async () => {
  const { browser, page } = await attach()
  const ids = async () => (await api<{ workflows: { id: string }[] }>(page, 'workflows', {})).workflows.map((w) => w.id)
  const before = new Set(await ids())
  const restorePrefs = await withPrefs(page, { lastNewThread: null, threadsGroup: 'bot', foldedThreadSections: [], workflowChatOpen: true })
  const name = `Beside a workflow e2e ${Date.now()}`
  const start = page.locator('.new-thread')
  const box = start.getByRole('textbox')
  const heading = start.getByRole('heading', { name: `New thread with ${name}` })
  let botId: string | undefined
  let thaw: (() => void) | undefined
  try {
    botId = (await workBot(page, name)).id
    await holdTask(page, botId, 'Already working')
    await page.locator('.nav-rail [data-page="workflows"]').click()
    await page.locator('.sidebar-header').getByRole('button', { name: 'New workflow', exact: true }).click()
    await start.locator('.thread-option[title="Choose a bot"]').click()
    await page.getByRole('menuitemradio', { name, exact: true }).click()
    await box.fill('Greet the team')
    thaw = freezeHost()
    await box.press('Enter')
    await expect(start.getByRole('button', { name: 'Send', exact: true })).toBeDisabled()
    await openPage(page, 'Threads')
    await expect(start).toBeVisible()
    await expect(heading).toHaveCount(0)
    const group = page.locator('aside.sidebar').getByRole('group', { name, exact: true })
    await group.locator('.thread-section-toggle').hover()
    await group.getByRole('button', { name: 'New thread', exact: true }).click()
    await expect(heading).toBeVisible()
  } finally {
    thaw?.()
    await restorePrefs()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    for (const id of await ids().catch(() => [])) if (!before.has(id)) await api(page, 'deleteWorkflow', { id }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})
