import { test, expect } from '@playwright/test'
import { api, attach, openPage, sidePanel, useEnglish, withPrefs, workBot } from './sandbox.ts'

useEnglish()

// An outside app asks a thread it started once that one ended, or the user stopped it
// (docs/features/conversations.md#an-outside-party-and-a-thread). A side session answers, so the user finds the thread
// where it was, as it ended, with the capsule of its conversation with the app on its page.

test('a thread answers the app that started it after it ended or was stopped, and stays in the list as it ended', async () => {
  test.setTimeout(180_000)
  const { browser, page } = await attach()
  const stamp = String(Date.now()).slice(-6)
  const app = `Cursor ${stamp}`
  const restore = await withPrefs(page, { listHidden: false, threadsGroup: 'folder' })
  let botId: string | undefined
  let client: string | undefined
  try {
    const made = await api<{ token: string; client: { id: string } }>(page, 'mcpClientCreate', { label: app, access: 'allow' })
    client = made.client.id
    botId = (await workBot(page, `Ended e2e ${stamp}`)).id
    // One session of the app, whose inbox the answers come to.
    const agent = { kind: 'codex', session: `ended-e2e-${stamp}`, process: '1-e2e', cwd: '/work/api' }
    const tool = <T>(name: string, args: object) => api<T>(page, 'agentCall', { agent, mcpToken: made.token, name, arguments: args })
    await openPage(page, 'Threads')

    for (const { title, status, question } of [
      { title: `Look around ${stamp}`, status: 'done', question: 'what did you find?' },
      { title: `Dig HOLD:never ${stamp}`, status: 'stopped', question: 'how far were you?' },
    ]) {
      const { thread } = await tool<{ thread: { taskId: string } }>('thread_launch', { botId, message: title, approval: 'allow' })
      const row = page.getByRole('region', { name: 'Recent', exact: true }).locator(`[data-thread-row="${title}"]`)
      await row.click()
      const own = page.locator('.detail:not([hidden])')
      if (status === 'stopped') {
        await own.locator('.composer:not(.side-panel *)').getByRole('button', { name: 'Stop', exact: true }).click()
        await page.getByRole('alertdialog', { name: 'Stop this task?' }).getByRole('button', { name: 'Stop', exact: true }).click()
      }
      await expect(row).toHaveAttribute('data-work-status', status, { timeout: 30_000 })

      await tool('send_message', { to: `thread:${thread.taskId}`, text: question })
      const inbox = async () => (await tool<{ letters: string }>('check_inbox', { waitSecs: 2 })).letters
      await expect.poll(inbox, { timeout: 60_000 }).toContain(`reply: ${question}`)

      const capsule = own.locator('.conversation-capsule:not(.side-panel *)', { hasText: app }).last()
      await expect(capsule).toContainText('Answered')
      await expect(row).toHaveAttribute('data-work-status', status)
      await page.screenshot({ path: test.info().outputPath(`${status}.png`) })
      await capsule.click()
      const talk = sidePanel(page).locator('.side-chat').filter({ visible: true })
      await expect(talk.getByText(question, { exact: true })).toBeVisible()
      await expect(talk.locator('.message.agent').getByText(`reply: ${question}`, { exact: true })).toBeVisible()
      await page.screenshot({ path: test.info().outputPath(`${status}-conversation.png`) })
    }
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (client) await api(page, 'mcpClientRevoke', { id: client }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await restore()
    await browser.close()
  }
})
