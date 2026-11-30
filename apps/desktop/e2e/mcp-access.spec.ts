import { test, expect } from '@playwright/test'
import { api, appPage, attach, echoBot, openPage } from './sandbox.ts'

// An outside app's session calls the host as `codync-host mcp network` does, with the token it was given.
const call = (mcpToken: string, name: string, args: unknown) => ({
  agent: { kind: 'codex', session: `mcp-e2e-${Date.now()}`, process: '1-e2e', cwd: '/work/api' },
  mcpToken, name, arguments: args,
})

test('an app given MCP access on Computers starts a thread that names it, and once revoked it leaves the list', async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const label = `MCP e2e ${stamp}`
  const title = `Started over MCP ${stamp}`
  let botId: string | undefined
  try {
    botId = (await echoBot(page, `MCP bot ${stamp}`)).id
    await openPage(page, 'Computers')
    const computers = appPage(page)
    await computers.getByRole('button', { name: 'Give an app access', exact: true }).click()
    const naming = page.getByRole('alertdialog').filter({ hasText: 'Give an app access' })
    await naming.getByLabel('Name').fill(label)
    await naming.getByRole('button', { name: 'Create', exact: true }).click()

    // Its token shows this once, in the command an agent runs.
    const shown = page.getByRole('alertdialog').filter({ hasText: 'Copy its token now' })
    const command = await shown.locator('.settings-token').innerText()
    const token = command.match(/CODYNC_MCP_TOKEN=(\S+)/)?.[1]
    expect(token, command).toBeTruthy()
    await shown.getByRole('button', { name: 'Done', exact: true }).click()
    const row = computers.locator('.settings-row', { hasText: label })
    await expect(row).toContainText('Expires in 30 days')

    await api(page, 'agentCall', call(token!, 'thread_launch', { botId, message: title }))
    await openPage(page, 'Threads')
    await page.locator(`[data-thread-row="${title}"]`).click()
    // The status line sits in the window bar, outside the thread's own view.
    await expect(page.getByText(`Started by ${label} (MCP)`, { exact: true })).toBeVisible()

    await openPage(page, 'Computers')
    await row.getByRole('button', { name: 'Revoke access', exact: true }).click()
    await page.getByRole('alertdialog').filter({ hasText: 'Its token stops working right away.' })
      .getByRole('button', { name: 'Revoke access', exact: true }).click()
    await expect(row).toHaveCount(0)
    await expect(api(page, 'agentCall', call(token!, 'thread_list', {}))).rejects.toThrow()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})
