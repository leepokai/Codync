import { test, expect } from '@playwright/test'
import { api, attach, workBot } from './sandbox.ts'

// A member that starts a task from its chat in a group (docs/features/groups-and-replies.md): the scripted agent
// (host/tests/fixtures/work_agent.py) calls `add_task` on an `ADD <title>|<brief>` line. The group shows the member's
// Started line; once the task's thread is done its report comes back to the member's chat in the group, which tells
// the room in its own words (`Relayed: …`), with no Finished line from the host. The Started line opens the member's
// thread on the task, whose bar names the group.
test('a member starts a task from a group, tells the room how it went, and its line opens the thread', async () => {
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

    const chat = page.locator('main').first()
    await expect(chat.getByText(`Started: ${title}`)).toBeVisible({ timeout: 30_000 })
    const relayed = chat.locator('.chat-row:not(.notice)').getByText(/^Relayed: /)
    await expect(relayed).toHaveCount(1, { timeout: 30_000 })
    await expect(chat.getByText(`Finished: ${title}`)).toHaveCount(0)

    // The member's own box has it, tagged with the group.
    const { bot } = await api<{ bot: { work: { title: string; group?: { id: string; name: string } }[] } }>(page, 'updateBot', { id: member.id })
    expect(bot.work.find((t) => t.title === title)?.group).toEqual({ id: group.id, name: groupName })

    // The report went to the group. The member's own chat has only what the member handed it from there.
    const own = await api<{ entries: { data: { conversation?: { id: string; group?: boolean; work?: boolean } } }[] }>(page, 'history', { botId: member.id })
    const lines = own.entries.flatMap((e) => (e.data.conversation ? [e.data.conversation] : []))
    expect(lines.length).toBeGreaterThan(0)
    expect(lines.every((line) => line.id === group.id && line.group && !line.work)).toBe(true)

    await page.locator('.group-task-line', { hasText: `Started: ${title}` }).click()
    await expect(page.getByText(`From group ${groupName}`)).toBeVisible()
  } finally {
    await api(page, 'stopWork', { botId: made[0] }).catch(() => {})
    for (const botId of made.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
