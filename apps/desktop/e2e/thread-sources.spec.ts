import { test, expect, type Page } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, hostStore, openPage, openTalk, sandbox, useEnglish, workAgent } from './sandbox.ts'

useEnglish()

// Whose words a thread got, and which thread asked the chat (docs/features/work.md, docs/features/mcp-access.md): an outside
// app's message is a quote naming the app, with the level its turn was lowered to only when it was, and a question from a
// delegated thread leaves a row in the bot's chat. host/tests/fixtures/work_agent.py with `modes` lists Claude's
// modes, so the host can hold a Bypass thread's turn to Ask.

const call = (mcpToken: string, name: string, args: unknown) => ({
  agent: { kind: 'codex', session: `sources-e2e-${Date.now()}`, process: '1-e2e', cwd: '/work/api' },
  mcpToken, name, arguments: args,
})

/** `app` hands `botId` a thread titled `title` in Bypass, opened in the app: only its own app writes into it. */
async function launchThread(page: Page, mcpToken: string, botId: string, title: string) {
  const launch = { botId, message: title, mode: 'bypassPermissions', approval: 'allow' }
  const { thread } = await api<{ thread: { taskId: string } }>(page, 'agentCall', call(mcpToken, 'thread_launch', launch))
  await openPage(page, 'Threads')
  await page.locator(`[data-thread-row="${title}"]`).click()
  return { botId, taskId: thread.taskId }
}

async function app(page: Page, label: string, access: string) {
  return api<{ token: string; client: { id: string } }>(page, 'mcpClientCreate', { label, access, scopes: ['threads', 'allThreads'] })
}

async function bypassBot(page: Page, name: string) {
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: `${fixtureCommand(workAgent)} modes steer`, connectors: [], skills: [], notify: false,
  })
  await api(page, 'updateBot', { id: bot.id, mode: 'bypassPermissions' })
  return bot.id
}

async function openThread(page: Page, botId: string, title: string) {
  const { taskId } = await api<{ taskId: string }>(page, 'startThread', { botId, text: title })
  await openPage(page, 'Threads')
  await page.locator(`[data-thread-row="${title}"]`).click()
  return taskId
}

test("an outside app's message is a quote that names the app, and says when its turn was lowered", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const made: string[] = []
  let botId: string | undefined
  try {
    const cursor = await app(page, `Cursor ${stamp}`, 'allow')
    made.push(cursor.client.id)
    botId = await bypassBot(page, `Sources e2e ${stamp}`)
    const thread = await launchThread(page, cursor.token, botId, `Fix login ${stamp}`)
    await expect(page.locator('.transcript')).toContainText('same session')
    const quote = (text: string) => page.locator('.chat-row', { has: page.locator('.work-thread-quote', { hasText: text }) })

    const update = (words: Record<string, string>) => api(page, 'agentCall', call(cursor.token, 'thread_update', { ...thread, ...words }))
    await update({ text: 'PERMISSION PERM_ALWAYS renamed', accessLimit: 'ask' })
    const held = quote('PERM_ALWAYS renamed')
    await expect(held).toContainText(`From Cursor ${stamp}`)
    await expect(held).toContainText('Held to Ask for this turn')
    await expect(page.locator('.message.user', { hasText: 'renamed' })).toHaveCount(0)
    const card = page.locator('.permission-card')
    await expect(card).toBeVisible()
    await expect(card.getByRole('button', { name: /always/i })).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath('held.png') })
    await card.getByRole('button', { name: 'Allow', exact: true }).click()

    await expect(page.locator('.transcript')).toContainText('approved')
    await update({ text: 'the changelog is out', title: `Fix login and docs ${stamp}` })
    await expect(quote('the changelog is out')).toContainText(`From Cursor ${stamp}`)
    await expect(quote('the changelog is out')).not.toContainText('Held to')

    // Its title follows the work everywhere, and opens what the app asked, with its name on each word.
    await expect(page.locator(`[data-thread-row="Fix login and docs ${stamp}"]`)).toBeVisible()
    await page.getByRole('button', { name: `Fix login and docs ${stamp}, view details` }).click()
    const words = page.getByRole('dialog')
    await expect(words.getByTestId('task-brief')).toContainText(`Fix login ${stamp}`)
    await expect(words.getByTestId('task-later')).toContainText(`Cursor ${stamp}`)
    await expect(words.getByTestId('task-later')).toContainText('the changelog is out')
    await page.screenshot({ path: test.info().outputPath('details.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    for (const id of made) await api(page, 'mcpClientRevoke', { id }).catch(() => {})
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})

test("a question from a delegated thread leaves a row in the bot's chat that opens their conversation", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const name = `Asked e2e ${stamp}`
  let botId: string | undefined
  try {
    botId = await bypassBot(page, name)
    await openThread(page, botId, `CHATQ:Private ${stamp}?; LOCAL_BUBBLE`)
    await expect(page.getByText('Only here', { exact: true })).toBeVisible()
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: name }).click()
    const row = page.locator('.transcript .conversation-capsule')
    await expect(row).toHaveCount(0)
    await expect(page.locator('.transcript')).not.toContainText('Only here')
    await api(page, 'send', { botId, text: `ADD Keep redirect ${stamp}|CHATQ:Keep redirect?;` })
    // The work with its report, whose page has the question too: it makes no line of its own.
    await expect(row).toHaveText([`Keep redirect ${stamp}· Done`], { timeout: 20_000 })
    await expect(page.locator('.transcript .fold-line-toggle')).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath('asked.png') })
    await row.click()
    // There the question is the thread's, under its own title; that leads on to the thread.
    const asker = page.locator('.details-panel .side-chat button.thread-name', { hasText: `Keep redirect ${stamp}` }).first()
    await expect(asker).toHaveText(`Keep redirect ${stamp}`)
    // The report too, which came once its work was over.
    const talk = page.locator('.details-panel .side-chat')
    await expect(talk.locator('.author-label', { hasText: `Keep redirect ${stamp}` })).toHaveCount(2)
    await expect(talk).not.toContainText('A deleted bot')
    await page.screenshot({ path: test.info().outputPath('named.png') })
    await asker.click()
    const incoming = page.locator('.details-panel .thread-chat .conversation-capsule', { hasText: name }).first()
    await expect(incoming).toHaveText(name)
    await incoming.click()
    await expect(page.locator('.details-panel .side-chat .transcript:visible')).toContainText('Keep redirect?')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("a thread that asks another bot is named over its question in the bots' conversation, and opens from there", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [asker, reviewer] = [`Asker e2e ${stamp}`, `Reviewer e2e ${stamp}`]
  const bots: string[] = []
  try {
    bots.push(await bypassBot(page, asker), await bypassBot(page, reviewer))
    const title = `Fix login ${stamp}`
    const taskId = await openThread(page, bots[0]!, title)
    // A message sent while its first turn runs would join that turn.
    await expect(page.locator('.transcript')).toContainText('same session')
    await api(page, 'send', { botId: bots[0], taskId, text: `BOTQ:${bots[1]} is the redirect safe?;`, clientNonce: `n${stamp}` })
    const asked = page.locator('.conversation-capsule', { hasText: reviewer })
    await expect(asked).toBeVisible()
    await asked.click()
    const thread = page.locator('.author-label button.thread-name', { hasText: asker })
    await expect(thread).toContainText(title)
    await page.screenshot({ path: test.info().outputPath('asker.png') })

    // From the other bot's chat too, where the thread isn't beside it. Once answered, it has folded away there.
    // The answer comes as a capsule of its own, for a moment beside the one it takes the place of.
    await expect(asked.last()).toContainText('Answered', { timeout: 60_000 })
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: reviewer }).click()
    await openTalk(page.locator('.transcript'), title, 'last')
    await thread.last().click()
    await expect(page.locator('.message.user', { hasText: title })).toBeVisible()
    // Its answer came as that conversation's capsule too, not as a quote.
    await expect(page.locator('.transcript .conversation-capsule', { hasText: reviewer }).last()).toContainText('Answered')
    await expect(page.locator('.work-thread-quote')).toHaveCount(0)
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("what another thread or bot answers is their conversation's capsule, which opens on the question and the answer", async () => {
  test.setTimeout(240_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [asker, sibling, reviewer, owner] = [`Fix login ${stamp}`, `Rate limits ${stamp}`, `Reviewer e2e ${stamp}`, `Answers e2e ${stamp}`]
  const bots: string[] = []
  try {
    bots.push(await bypassBot(page, owner), await bypassBot(page, reviewer))
    const working = async (title: string) => {
      type Row = { id: string; title: string; status: string; thread: string }
      const row = async () => (await api<{ bot: { work: Row[] } }>(page, 'updateBot', { id: bots[0] })).bot.work.find((t) => t.title === title)
      await api(page, 'send', { botId: bots[0], text: `ADD ${title}|HOLD:on` })
      await expect.poll(async () => (await row())?.status, { timeout: 20_000 }).toBe('working')
      return (await row())!
    }
    const [asked, asking] = [await working(sibling), await working(asker)]
    await openPage(page, 'Threads')
    await page.locator(`[data-thread-row="${asker}"]`).click()
    const ask = (to: string, text: string) => api(page, 'chatCall', { botId: asking.thread, name: 'send_message', arguments: { to, text } })
    const capsule = (name: string) => page.locator('.transcript .conversation-capsule', { hasText: name })
    // Each side answers from an agent process of its own, started for the question: 2 s, and past 20 s on a loaded Mac.
    const answered = (name: string) => expect(capsule(name).last()).toContainText('Answered', { timeout: 60_000 })

    await ask(`thread:${asked.id}`, 'what will you change?')
    await answered(sibling)
    await ask(`bot:${bots[1]}`, 'is the redirect safe?')
    await answered(reviewer)
    // Its own bot, after the capsule its assignment came in.
    await ask(`bot:${bots[0]}`, 'which branch?')
    await answered(owner)
    await expect(page.locator('.work-thread-quote')).toHaveCount(0)
    await page.screenshot({ path: test.info().outputPath('answered.png') })

    // The words are there: its round, the question it opens on, and the answer under it, once.
    const talk = page.locator('.details-panel .side-chat .transcript:visible')
    for (const [name, question, answer] of [
      [sibling, 'what will you change?', 'Heard thread: what will you change?'],
      [owner, 'which branch?', 'Chat: which branch?'],
    ] as const) {
      await capsule(name).last().click()
      await expect(talk.getByText(question, { exact: true })).toBeInViewport()
      await expect(talk.locator('.message.agent').getByText(answer, { exact: true })).toHaveCount(1)
    }
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("two threads that ended days ago still open what they said to each other", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const [asker, asked] = [`Old asker ${stamp}`, `Old asked ${stamp}`]
  let botId: string | undefined
  try {
    botId = await bypassBot(page, `Days ago e2e ${stamp}`)
    const work = async () => (await api<{ bot: { work: { title: string; status: string }[] } }>(page, 'updateBot', { id: botId })).bot.work
    const standing = async () => Object.fromEntries((await work()).map((t) => [t.title, t.status]))
    await api(page, 'send', { botId, text: `ADD ${asked}|HOLD:old` })
    await expect.poll(standing, { timeout: 20_000 }).toEqual({ [asked]: 'working' })
    await api(page, 'send', { botId, text: `ADD ${asker}|PEERQ:${asked};` })
    await expect.poll(standing, { timeout: 20_000 }).toEqual({ [asked]: 'working', [asker]: 'done' })
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-old'), '')
    await expect.poll(standing, { timeout: 20_000 }).toEqual({ [asked]: 'done', [asker]: 'done' })

    // Two days on: the bot's work carries the last day's ended threads, the Threads list the older ones too. Again until
    // it holds: the host may be writing the same row, once the last report is read.
    const twoDaysOn = () => hostStore((db) => {
      const key = `work.${botId}`
      const tasks = JSON.parse((db.prepare('SELECT v FROM kv WHERE k = ?').get(key) as { v: string }).v) as { endedAt: number }[]
      for (const task of tasks) task.endedAt = Date.now() - 2 * 24 * 3_600_000
      db.prepare('UPDATE kv SET v = ? WHERE k = ?').run(JSON.stringify(tasks), key)
    })
    await expect.poll(() => { twoDaysOn(); return work() }, { timeout: 20_000 }).toEqual([])
    // The app's on-device copy still has them as work: read the bots from the host again.
    await page.evaluate(() => Object.keys(localStorage).filter((k) => k.startsWith('codync-mirror-')).forEach((k) => localStorage.removeItem(k)))
    await page.reload()
    await expect(page.locator('.roster-row', { hasText: `Days ago e2e ${stamp}` })).toBeVisible()
    await openPage(page, 'Threads')

    await page.locator(`[data-thread-row="${asker}"]`).click({ timeout: 15_000 })
    await page.locator('.conversation-capsule', { hasText: asked }).first().click({ timeout: 15_000 })
    await expect(page.locator('.details-panel .side-chat .transcript')).toBeVisible()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
