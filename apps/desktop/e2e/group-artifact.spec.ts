import { test, expect } from '@playwright/test'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, openDetails, rosterRow } from './sandbox.ts'

type Entry = { id: string; kind: string; data: { author?: string; text?: string; artifact?: { id: string }; files?: { id: string; name: string }[]; replyTo?: { artifact?: string } } }

const history = async (page: Parameters<typeof api>[0], botId: string) =>
  (await api<{ entries: Entry[] }>(page, 'history', { botId })).entries

// A member bot's file and artifact land in the group as its messages; the artifact opens from the group and from the
// bot's Library, and the viewer's message box quotes the group's card from either chat (`chat::replies`).
test('a member bot shares a file and an artifact in a group', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const name = `Group member ${stamp}`
  const groupName = `Group room ${stamp}`
  const ids: string[] = []
  try {
    const agent = join(resolve(__dirname, '../../..'), 'host/tests/fixtures/artifact_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
    })
    ids.push(bot.id)
    const { bot: group } = await api<{ bot: { id: string } }>(page, 'createBot', { name: groupName, kind: 'group', members: [bot.id] })
    ids.push(group.id)
    await rosterRow(page, groupName).click()

    // send_file: the card is in the room, signed by the bot, and reads through the group.
    await api(page, 'send', { botId: group.id, text: 'share-file' })
    await expect(page.locator('.file-card', { hasText: 'notes.txt' })).toBeVisible()
    const fileEntry = (await history(page, group.id)).find((e) => e.data.files?.some((f) => f.name === 'notes.txt'))!
    expect(fileEntry.data.author).toBe(bot.id)
    const chunk = await api<{ data: string }>(page, 'readFile', { entryId: fileEntry.id, fileId: fileEntry.data.files![0].id, offset: 0 })
    expect(Buffer.from(chunk.data, 'base64').toString()).toBe('notes')

    // publish_artifact: the card is in the room, opens, and its message box sends to the group quoting it.
    await api(page, 'send', { botId: group.id, text: 'make-artifact' })
    const card = page.locator('.artifact-card', { hasText: 'Weekly report' }).last()
    await expect(card).toBeVisible()
    const cardEntry = (await history(page, group.id)).find((e) => e.data.artifact)!
    expect(cardEntry.data.author).toBe(bot.id)
    const artifactId = cardEntry.data.artifact!.id
    const layer = page.locator('.artifact-layer')
    await card.click()
    await expect(layer.locator('iframe').contentFrame().locator('h1')).toHaveText('Weekly report')
    const unfold = layer.getByRole('button', { name: 'Message about “Weekly report”', exact: true })
    const composer = layer.locator('.composer .composer-input')
    await unfold.click()
    await expect(composer).toBeFocused()
    await composer.fill('looks good')
    await composer.press('Enter')
    // Sent, the box folds away: the page shows whole while the bot works on it.
    await expect(composer).toHaveCount(0)
    await expect(unfold).toBeVisible()
    await expect.poll(async () => (await history(page, group.id)).find((e) => e.data.text === 'looks good')?.data.replyTo?.artifact).toBe(artifactId)
    await layer.getByRole('button', { name: 'Close artifact', exact: true }).click()
    await expect(layer).toBeHidden()

    // The bot's own Library lists it; its viewer's message box sends to the bot's chat, quoting the group's card.
    await rosterRow(page, name).click()
    const panel = await openDetails(page, 'Library')
    await panel.locator('.library-row-open', { hasText: 'Weekly report' }).click()
    await expect(layer.locator('iframe').contentFrame().locator('h1')).toHaveText('Weekly report')
    await unfold.click()
    await composer.fill('tighten it')
    await composer.press('Enter')
    await expect.poll(async () => (await history(page, bot.id)).find((e) => e.data.text === 'tighten it')?.data.replyTo?.artifact).toBe(artifactId)
    await layer.getByRole('button', { name: 'Close artifact', exact: true }).click()
  } finally {
    for (const botId of ids.reverse()) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
