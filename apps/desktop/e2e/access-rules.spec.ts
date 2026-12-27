import { test, expect } from '@playwright/test'
import { api, appPage, attach, echoBot, openPage } from './sandbox.ts'

type Row = { from: string; to: string; access: string; network?: string; defaultLevel?: string; inherited?: boolean }
type View = { accessRules?: { kind: string; levels: string[]; rows: Row[]; access?: string }[] }

/** The table as the host saves it: not the rows it filled in for the apps that follow the default. */
const table = (view: View) =>
  (view.accessRules ?? []).flatMap((g) => g.rows.filter((r) => !r.inherited).map(({ from, to, access, network }) => ({ from, to, access, network })))

const group = (view: View, kind: string) => view.accessRules?.find((g) => g.kind === kind)

test("the Network page groups the access rules, a session's level changes there, a rule for one bot is added and deleted, and a bot's cloud switch shows as its row", async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  let botId: string | undefined
  const before = await api<View>(page, 'networkView', {})
  try {
    // Every sender kind with the levels it can take; the catch-alls show even with no rule saved.
    expect(group(before, 'cloud')?.levels).toEqual(['deny', 'read', 'ask', 'auto', 'allow'])
    expect(group(before, 'session')?.rows.at(-1)).toMatchObject({ from: 'session:*', to: '*' })

    const name = `Access e2e ${Date.now()}`
    botId = (await echoBot(page, name)).id
    await api(page, 'updateBot', { id: botId, reachableByAssistants: false })

    await openPage(page, 'Network')
    const settings = appPage(page)
    await expect(settings.getByText('Who may do what here', { exact: true })).toBeVisible()
    // The bot editor's switch is one row of the cloud group.
    await expect(settings.locator('.settings-row', { hasText: `Any assistant → ${name}` })).toContainText('Deny')

    const sessions = settings.locator('.settings-row', { hasText: 'Any session → any bot' })
    await sessions.locator('.choice-picker').click()
    await page.getByRole('menuitemradio', { name: 'Ask for every request', exact: true }).click()
    await expect(sessions).toContainText('Ask for every request')
    await expect.poll(async () => group(await api<View>(page, 'networkView', {}), 'session')?.rows.at(-1)?.access).toBe('ask')

    // A rule for one bot, added in its sheet, comes before the catch-all; then it's deleted.
    await settings.locator('section', { hasText: 'Who may do what here' }).getByRole('button', { name: 'Add rule' }).click()
    const sheet = page.locator('.network-sheet')
    await sheet.locator('.value-row', { hasText: 'From' }).locator('.choice-picker').click()
    await page.getByRole('menuitemradio', { name: 'Any session', exact: true }).click()
    await sheet.locator('.choice-row', { hasText: 'Read only' }).click()
    await sheet.locator('.value-row', { hasText: 'To bot' }).locator('.choice-picker').click()
    await page.getByRole('menuitemradio', { name, exact: true }).click()
    await sheet.getByRole('button', { name: 'Add rule' }).click()
    await expect(sheet).toHaveCount(0)
    const added = settings.locator('.settings-row', { hasText: `Any session → ${name}` })
    await expect(added).toContainText('Read only')
    const rows = async () => group(await api<View>(page, 'networkView', {}), 'session')?.rows.map(({ from, to, access }) => ({ from, to, access }))
    await expect.poll(rows).toEqual([{ from: 'session:*', to: botId, access: 'read' }, { from: 'session:*', to: '*', access: 'ask' }])
    await added.getByRole('button', { name: 'Delete rule' }).click()
    await expect(added).toHaveCount(0)
    await expect.poll(rows).toEqual([{ from: 'session:*', to: '*', access: 'ask' }])
  } finally {
    // The table as it was.
    await api(page, 'setAccessRules', { rows: table(before) }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})

test("a rule from one outside app to another is added, changed and deleted on the Network page, and says it goes to an app", async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [zed, cursor] = [`Zed ${stamp}`, `Cursor ${stamp}`]
  const made: string[] = []
  const between = async () =>
    group(await api<View>(page, 'networkView', {}), 'app')?.rows.filter((r) => r.from === `app:${made[0]}` && r.to === `app:${made[1]}`).map((r) => r.access)
  try {
    for (const label of [zed, cursor]) {
      made.push((await api<{ client: { id: string } }>(page, 'mcpClientCreate', { label, access: 'auto', scopes: ['threads', 'allThreads'] })).client.id)
    }
    await openPage(page, 'Network')
    const settings = appPage(page)
    await settings.locator('section', { hasText: 'Who may do what here' }).getByRole('button', { name: 'Add rule' }).click()
    const sheet = page.locator('.network-sheet')
    await sheet.locator('.value-row', { hasText: 'From' }).locator('.choice-picker').click()
    await page.getByRole('menuitemradio', { name: zed, exact: true }).click()
    await sheet.locator('.value-row', { hasText: 'To app' }).locator('.choice-picker').click()
    // An app is never offered as its own receiver, and no bot stands among the apps.
    await expect(page.getByRole('menuitemradio', { name: zed, exact: true })).toHaveCount(0)
    await expect(page.getByRole('menuitemradio', { name: 'Any bot here', exact: true })).toHaveCount(0)
    await page.getByRole('menuitemradio', { name: cursor, exact: true }).click()
    await sheet.locator('.choice-row', { hasText: 'Ask for every request' }).click()
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/app-rule-sheet.png` })
    await sheet.getByRole('button', { name: 'Add rule' }).click()
    await expect(sheet).toHaveCount(0)

    const row = settings.locator('.settings-row', { hasText: `${zed} → ${cursor} App` })
    await expect(row).toContainText('Ask for every request')
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/app-rule-row.png` })
    await expect.poll(between).toEqual(['ask'])

    await row.locator('.choice-picker').click()
    await page.getByRole('menuitemradio', { name: 'Deny', exact: true }).click()
    await expect.poll(between).toEqual(['deny'])
    await row.getByRole('button', { name: 'Delete rule' }).click()
    await expect(row).toHaveCount(0)
    await expect.poll(between).toEqual([])
  } finally {
    for (const id of made) await api(page, 'mcpClientRevoke', { id }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})

test("a default is changed and put back, an app without a level of its own follows it, and this computer's own row changes too", async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const made: string[] = []
  const view = () => api<View>(page, 'networkView', {})
  const before = await view()
  const levelOf = async (from: string) => group(await view(), 'app')?.rows.find((r) => r.from === from && r.to === '*')?.access
  try {
    // Every level at its default, as a computer nobody has changed.
    const defaults = table(before).map((r) => (r.from === 'app:*' ? { ...r, access: r.to === '*' ? 'auto' : 'allow' } : r))
    await api(page, 'setAccessRules', { rows: defaults, local: 'allow' })
    for (const label of [`Follows ${stamp}`, `Own ${stamp}`]) {
      made.push((await api<{ client: { id: string } }>(page, 'mcpClientCreate', { label })).client.id)
    }
    await api(page, 'mcpClientUpdate', { id: made[1], access: 'read' })
    await openPage(page, 'Network')
    const card = appPage(page).locator('section', { hasText: 'Who may do what here' })
    const row = (text: string) => card.locator('.settings-row', { hasText: text })
    const pick = async (text: string, level: string) => {
      await row(text).locator('.choice-picker').click()
      await page.getByRole('menuitemradio', { name: level }).click()
    }

    const apps = 'Any app → any bot'
    // Only an app with a level of its own is listed, and the default can't be deleted.
    await expect(row(`Own ${stamp} → any bot`)).toContainText('Read only')
    await expect(row(`Follows ${stamp}`)).toHaveCount(0)
    await expect(row(apps).getByRole('button', { name: 'Delete rule' })).toHaveCount(0)
    await expect(row('Any app → Any app')).toContainText('As the sending app')
    await expect(row(apps).getByRole('button', { name: 'Restore default' })).toHaveCount(0)

    await pick(apps, 'Ask for every request')
    await expect(row(apps)).toContainText('Default: Auto')
    await expect.poll(() => levelOf(`app:${made[0]}`)).toBe('ask')
    expect(await levelOf(`app:${made[1]}`)).toBe('read')
    if (process.env.SHOTS) await page.screenshot({ path: `${process.env.SHOTS}/defaults.png` })
    await row(apps).getByRole('button', { name: 'Restore default' }).click()
    await expect(row(apps)).not.toContainText('Default: Auto')
    await expect.poll(() => levelOf(`app:${made[0]}`)).toBe('auto')

    // Deleting the app's own level has it follow the default.
    await row(`Own ${stamp} → any bot`).getByRole('button', { name: 'Delete rule' }).click()
    await expect(row(`Own ${stamp}`)).toHaveCount(0)
    await expect.poll(() => levelOf(`app:${made[1]}`)).toBe('auto')

    const local = 'Between your threads and bots'
    const own = async () => group(await view(), 'local')?.access
    await pick(local, 'Ask for every request')
    await expect.poll(own).toBe('ask')
    await row(local).getByRole('button', { name: 'Restore default' }).click()
    await expect.poll(own).toBe('allow')
  } finally {
    for (const id of made) await api(page, 'mcpClientRevoke', { id }).catch(() => {})
    await api(page, 'setAccessRules', { rows: table(before), local: group(before, 'local')?.access }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})
