import { test, expect } from '@playwright/test'
import { api, attach, workBot } from './sandbox.ts'

// A member that starts a task while it answers in a group (docs/features/groups-and-replies.md): the scripted agent
// (host/tests/fixtures/work_agent.py) calls `add_task` on an `ADD <title>|<brief>` line. The group shows the member's
// Started line, then the Finished line once the task's thread is done; the line opens the member's thread on the task,
// whose bar names the group.
test('a member starts a task from a group, the group hears how it went, and its line opens the thread', async () => {
  const { browser, page } = await attach()
  const made: string[] = []
  try {
    const stamp = String(Date.now()).slice(-8)
    const member = await workBot(page, `Crew ${stamp}`)
    made.push(member.id)
    const groupName = `Room ${stamp}`
    const { bot: group } = await api<{ bot: { id: string } }>(page, 'createBot', { name: groupName, kind: 'group', members: [member.id] })
    made.push(group.id)
    await page.locator('.roster-row', { hasText: groupName }).click()

    const title = `Docs pass ${stamp}`
    await api(page, 'send', { botId: group.id, text: `@Crew ${stamp}\nADD ${title}|done` })

    const chat = page.locator('.chat-scroll, main').first()
    await expect(chat.getByText(`Started: ${title}`)).toBeVisible({ timeout: 30_000 })
    await expect(chat.getByText(`Finished: ${title}`)).toBeVisible({ timeout: 30_000 })

    // The member's own box has it, tagged with the group.
    const { bot } = await api<{ bot: { work: { title: string; group?: { id: string; name: string } }[] } }>(page, 'updateBot', { id: member.id })
    expect(bot.work.find((t) => t.title === title)?.group).toEqual({ id: group.id, name: groupName })

    await page.locator('.group-task-line', { hasText: `Finished: ${title}` }).click()
    await expect(page.getByText(`From group ${groupName}`)).toBeVisible()
  } finally {
    await api(page, 'stopWork', { botId: made[0] }).catch(() => {})
    for (const botId of made.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
