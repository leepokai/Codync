import { test, expect } from '@playwright/test'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openPage, workAgent } from './sandbox.ts'

const missing = process.platform === 'win32' ? 'C:\\nonexistent\\codync\\server.exe' : '/nonexistent/codync/server'

// A bot's local connector whose command isn't on this computer stays out of its session: the turns still run, and
// the chat says why once (Antigravity failed every turn for such a server).
test("a connector whose command isn't here leaves the chat working and says so once", async () => {
  test.fixme(process.platform === 'win32', "Windows: the connector's command loses its backslashes (#1267).")
  const { browser, page } = await attach()
  const stamp = Date.now()
  const connectorName = `Gone e2e ${stamp}`
  const name = `Connector gone e2e ${stamp}`
  let connector: string | undefined
  let botId: string | undefined
  try {
    connector = (await api<{ connector: { id: string } }>(page, 'installConnector', { name: connectorName, command: missing })).connector.id
    botId = (await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(workAgent), connectors: [connector], skills: [], notify: false,
    })).bot.id
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    await api(page, 'send', { botId, text: 'first hello' })
    await expect(chat.getByText('reply: first hello')).toBeVisible({ timeout: 30_000 })
    await api(page, 'send', { botId, text: 'second hello' })
    await expect(chat.getByText('reply: second hello')).toBeVisible({ timeout: 30_000 })
    const notice = chat.getByText(`The connector ${connectorName} isn't in this chat`)
    await expect(notice).toHaveCount(1)
    await expect(notice).toContainText(`it runs with ${missing}, which isn't installed on this computer`)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (connector) await api(page, 'removeConnector', { id: connector }).catch(() => {})
    await browser.close()
  }
})
