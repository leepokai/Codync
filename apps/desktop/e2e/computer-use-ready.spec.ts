import { test, expect } from '@playwright/test'
import { createConnection, type Socket } from 'node:net'
import { join } from 'node:path'
import { api, attach, openDetails, openPage, rosterRow, sandbox, workBot } from './sandbox.ts'

const SETUP = 'Set it up on that computer: Settings → Computer access.'

/** Connects as Codync Screen with both grants (protocol: host/crates/screen-protocol), as e2e/screen-helper-stand-in.mjs does
 * without the picture. */
function grantedHelper(): Promise<Socket> {
  return new Promise((resolve, reject) => {
    const socket = createConnection(join(sandbox().home, 'screen.sock'), () => {
      socket.write(`${JSON.stringify({ jsonrpc: '2.0', method: 'status', params: {
        platform: 'macos', capture: true, input: true, displays: [{ id: 1, name: 'Stand-in', width: 1512, height: 982, main: true }],
      } })}\n`)
      resolve(socket)
    })
    socket.on('error', reject)
  })
}

// docs/features/computer-use.md: on macOS bots can use the computer only once Codync Screen runs with Remote screen on
// and both grants; the host's `capabilities` say so, and the Computer tab and the Computers page show it.
test('the Computer tab asks for setup until Codync Screen runs with its grants, then not', async () => {
  test.skip(process.platform !== 'darwin', 'Codync Screen takes part in computer use only on macOS (and some Linux desktops).')
  const { browser, page } = await attach()
  const name = `Computer use e2e ${Date.now()}`
  let botId: string | undefined
  let helper: Socket | undefined
  try {
    expect((await api<{ computerUse: boolean; connected: boolean }>(page, 'screenStatus', {})).connected).toBe(false)
    botId = (await workBot(page, name)).id
    await openPage(page, 'Bots')
    await rosterRow(page, name).click()
    const card = (await openDetails(page, 'Computer')).locator('.details-switch', { hasText: 'Use the computer' })
    await expect(card).toContainText(SETUP)

    helper = await grantedHelper()
    await expect.poll(async () => (await api<{ computerUse: boolean }>(page, 'screenStatus', {})).computerUse).toBe(true)
    await expect(card).not.toContainText(SETUP)
    expect((await api<{ capabilities: { feature: string; level: string }[] }>(page, 'screenStatus', {})).capabilities.map((c) => [c.feature, c.level]))
      .toEqual([['computerUse', 'full'], ['remoteScreen', 'full']])

    helper.destroy()
    helper = undefined
    await expect.poll(async () => (await api<{ computerUse: boolean }>(page, 'screenStatus', {})).computerUse).toBe(false)
    await expect(card).toContainText(SETUP)
  } finally {
    helper?.destroy()
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
