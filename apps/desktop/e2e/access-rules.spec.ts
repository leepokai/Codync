import { test, expect } from '@playwright/test'
import { api, appPage, attach, echoBot, openPage } from './sandbox.ts'

type Row = { from: string; to: string; access: string; network?: string }
type View = { accessRules?: { kind: string; levels: string[]; rows: Row[] }[] }

const group = (view: View, kind: string) => view.accessRules?.find((g) => g.kind === kind)

test("the Network page groups the access rules, a session's level changes there, and a bot's cloud switch shows as its row", async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  let botId: string | undefined
  const before = await api<View>(page, 'networkView', {})
  try {
    // Every sender kind with the levels it can take; the catch-alls show even with no rule saved.
    expect(group(before, 'cloud')?.levels).toEqual(['deny', 'read', 'ask', 'auto', 'allow'])
    expect(group(before, 'session')?.rows.at(-1)).toMatchObject({ from: 'session:*', to: '*' })

    botId = (await echoBot(page, `Access e2e ${Date.now()}`)).id
    await api(page, 'updateBot', { id: botId, reachableByAssistants: false })

    await openPage(page, 'Network')
    const settings = appPage(page)
    await expect(settings.getByText('Cloud assistants', { exact: true }).first()).toBeVisible()
    await expect(settings.getByText('Sessions on this computer', { exact: true })).toBeVisible()
    // The bot editor's switch is one row of the cloud group.
    await expect(settings.locator('.settings-row', { hasText: 'Any assistant → Access e2e' })).toContainText('Deny')

    const sessions = settings.locator('.settings-row', { hasText: 'Any session → any bot' })
    await sessions.locator('.choice-picker').click()
    await page.getByRole('menuitemradio', { name: 'Ask for every request', exact: true }).click()
    await expect(sessions).toContainText('Ask for every request')
    await expect.poll(async () => group(await api<View>(page, 'networkView', {}), 'session')?.rows.at(-1)?.access).toBe('ask')
  } finally {
    // The table as it was.
    await api(page, 'setAccessRules', { rows: (before.accessRules ?? []).flatMap((g) => g.rows.map(({ from, to, access, network }) => ({ from, to, access, network }))) }).catch(() => {})
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})
