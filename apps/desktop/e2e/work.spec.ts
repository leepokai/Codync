import { test, expect, type Locator, type Page } from '@playwright/test'
import { readFileSync, unlinkSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'
import { isCut } from '../src/renderer/lib/cut-text.ts'
import { expectCenteredRecords } from './centered-records.ts'
import { fixtureCommand } from './fixture-command.ts'
import { api, attach, claudeStatusline, jsonLines, keepPrefs, NO_STAND_INS, openDetails, openPage, sandbox, shoot, shownTalks, taskRow, typeMessage, withUsageShown, workAgent, workBot } from './sandbox.ts'

/** Why the background-work specs skip themselves on Windows. */
const NO_BACKGROUND_SESSIONS = "Windows has no sessions to tell what a thread left running in the background (host/src/agent/bot/background_work.rs)."

/** The prompts of the thread working task `title`, as the scripted agent logged them in the bot's folder. */
const threadPrompts = (botId: string, title: string) =>
  jsonLines<{ session: string; text: string }>(join(sandbox().home, 'bots', botId, 'workspace', 'prompts.jsonl'))
    .filter((p) => p.text.includes('<task_brief ') && p.text.includes(`"${title}"`))

// The event box (docs/features/work.md) on the scripted agent host/tests/fixtures/work_agent.py:
//   - A message line `ADD <title>|<brief>` in the bot's chat adds a task (reply `Added: {"taskId":…}`); titles are
//     unique. Any message that is no command is answered `reply: <its last line>`.
//   - The brief decides what the task's thread does. `HOLD:<name>`: it works until it is stopped (or a file
//     `release-<name>` appears in the bot's workspace). `PERMISSION`: it asks for approval (a card titled
//     `Run the tests`, one option, shown as the agent names it, `Allow`; `PERM_DENY`: also `Deny`, after which it reports
//     `refused`) and goes on once answered. Neither: it finishes at once.
//   - `SIGNIN`: the thread's turn fails once asking to sign in, and goes through when its message comes again.
//   - `WORKFLOW:<name>` (on an agent started with `tasks`): its turn ends while a workflow it reports runs in the
//     background, which ends once `release-<name>` appears; then the agent reports by itself.
//   - A thread's report comes back to the chat as `Relayed: …`.
//   - What the user writes to a task's thread is a turn of that thread, answered `Thread <their words>: same session`
//     (or `picked up`); words that hold `HOLD:<name>` keep that turn working, and `ASK` raises a choice card
//     (`Which?`, A or B) first.
const HOLD = 'HOLD:e2e'
const ASKS = 'Run the tests'

interface Task { id: string; title: string; status: string; model?: { id: string | null; options: Record<string, string> }; permissions?: { mode?: string | null; own?: boolean } }
interface BotState { harnessMcp?: boolean; status: string; maxThreads: number | null; slowNearLimit?: boolean; pauseNearLimit?: boolean; pauseNearLimitPercent?: number; limits?: Record<string, { on: boolean; at: number }>; agentMessaging?: boolean | null; work: Task[] }

/** The bot as the host has it: an update that changes nothing answers with the bot. */
const botState = async (page: Page, botId: string) => (await api<{ bot: BotState }>(page, 'updateBot', { id: botId })).bot

/** The statuses of the bot's tasks, by title. */
const statuses = async (page: Page, botId: string) => Object.fromEntries((await botState(page, botId)).work.map((t) => [t.title, t.status]))

/** A bot on the scripted agent with its chat open; `maxThreads` sets how many of its threads may run at once. */
async function openBot(page: Page, name: string, maxThreads?: number, backend?: string) {
  const bot = await workBot(page, name, backend)
  if (maxThreads) await api(page, 'updateBot', { id: bot.id, maxThreads })
  await page.locator('.roster-row', { hasText: name }).click()
  return bot.id
}

/** Has the bot add a task, and waits until its box has it and its own turn is over (the next message is a new turn). */
async function addWork(page: Page, botId: string, title: string, brief: string) {
  await api(page, 'send', { botId, text: `ADD ${title}|${brief}` })
  // The bot's agent process starts for this turn (a Python script), which took over 5 s on a loaded CI runner.
  await expect.poll(async () => {
    const bot = await botState(page, botId)
    return bot.status === 'idle' && bot.work.some((t) => t.title === title)
  }, { timeout: 20_000 }).toBe(true)
}

/** Waits until task `title`'s thread asks the user: its own agent process and session start first, which took over 10 s
 * on a loaded Mac. */
async function threadAsks(page: Page, botId: string, title: string) {
  await expect.poll(async () => (await statuses(page, botId))[title], { timeout: 30_000 }).toBe('needsYou')
}

/** Rewinds the bot's chat to the message that added task `title`. */
async function rewindToAdd(page: Page, botId: string, title: string) {
  const { entries } = await api<{ entries: { id: string; kind: string; data: { text?: string } }[] }>(page, 'history', { botId })
  const added = entries.find((e) => e.kind === 'user' && e.data.text?.startsWith(`ADD ${title}`))
  expect(added, `the message that added "${title}"`).toBeTruthy()
  await api(page, 'rewind', { botId, entryId: added!.id })
}

/** Stops the bot's work and deletes it. */
async function cleanUp(page: Page, botId: string | undefined) {
  if (!botId) return
  await api(page, 'stopWork', { botId }).catch(() => {})
  await api(page, 'stop', { botId }).catch(() => {})
  await api(page, 'deleteBot', { botId }).catch(() => {})
}

/** Ends agent `backend`'s rest on this computer, through a bot of its own that switches back to it. */
async function endRest(page: Page, backend: string) {
  const bot = await workBot(page, `Rest ${backend} e2e ${Date.now()}`, backend)
  try {
    await api(page, 'switchBack', { botId: bot.id })
    await expect.poll(async () => ((await api<{ bot: { resting?: unknown[] } }>(page, 'updateBot', { id: bot.id })).bot.resting ?? []).length).toBe(0)
  } finally {
    await api(page, 'deleteBot', { botId: bot.id }).catch(() => {})
  }
}

const capsule = (page: Page) => page.locator('.work-capsule')

/** Opens the bot's Details from the capsule. */
async function openDetailsFromCapsule(page: Page) {
  await capsule(page).locator('.work-capsule-open').click()
  const details = page.locator('.details-panel')
  await expect(details.getByRole('tab', { name: 'Details', exact: true })).toHaveAttribute('aria-selected', 'true')
  return details
}

/** A section of the Details timeline, by its title. */
const section = (details: Locator, title: string) =>
  details.locator('.details-section', { has: details.page().locator('.details-section-title', { hasText: new RegExp(`^${title}$`) }) })

/** A task's row in a section. */
const row = (details: Locator, title: string, task: string) => taskRow(section(details, title), task)

/** The pane's tab shown, from its tab row only: a view's own tabs (Memory's About you / This bot / Dreams) are not the pane's. */
const shownTab = (details: Locator) => details.locator('.panel-tabs-row').getByRole('tab', { selected: true })

/** The thread the inspector shows in a tab, in the chat's form. */
const threadPanel = (details: Locator) => details.locator('.thread-chat')

/** The open thread's status, on top of its tab. */
const threadStatus = (details: Locator) => threadPanel(details).locator('.thread-chat-status')

/** Opens the thread of a task's row: a new tab of the pane, named by the task and shown, with no dialog. */
async function openThread(details: Locator, taskRow: Locator) {
  await taskRow.locator('.work-row-open').click()
  const thread = threadPanel(details)
  await expect(thread).toBeVisible()
  // A thread's tab carries its task's name as its tip; the views' tabs have none.
  await expect(shownTab(details)).toHaveAttribute('title', /.+/)
  await expect(details.page().getByRole('dialog')).toHaveCount(0)
  return thread
}

/** Closes the thread's tab (the pane shows the tab beside it), then back to Details. */
async function closeThread(details: Locator) {
  const tab = shownTab(details)
  const name = (await tab.getAttribute('title')) ?? ''
  await details.getByRole('button', { name: `Close ${name}` }).click()
  await expect(threadPanel(details)).toHaveCount(0)
  await expect(shownTab(details)).not.toHaveAttribute('title', /.+/)
  await details.getByRole('tab', { name: 'Details', exact: true }).click()
}

/** Writes to the open thread. */
async function typeInThread(details: Locator, text: string) {
  const box = threadPanel(details).getByRole('textbox', { name: 'Message this thread' })
  await box.fill(text)
  await box.press('Enter')
}

/** A 1×1 PNG, as base64. */
const PIXEL = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII='

/** Drops a picture called `name` on the open thread's box. */
async function dropImageInThread(details: Locator, name: string) {
  await threadPanel(details).locator('.composer').evaluate((box, [file, pixel]) => {
    const data = new DataTransfer()
    data.items.add(new File([Uint8Array.from(atob(pixel!), (c) => c.charCodeAt(0))], file!, { type: 'image/png' }))
    box.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true }))
  }, [name, PIXEL])
  // A picture's chip is its thumbnail, named only by its remove button.
  await expect(threadPanel(details).locator('.file-chips').getByRole('button', { name: `Remove ${name}` })).toBeVisible()
}

/** A row's icon action, which shows once the row is hovered. */
async function hoverAction(taskRow: Locator, name: string) {
  await taskRow.hover()
  await taskRow.getByRole('button', { name, exact: true }).click()
}

test("a thread in a Details tab ends its status with the usage ring, which opens Usage", async () => {
  const { browser, page } = await attach()
  const name = `Ring tab e2e ${Date.now()}`
  // The ring reads Claude Code's plan only while the Usage page shows it.
  const restoreUsage = await withUsageShown(page, 'claude', true)
  let botId: string | undefined
  try {
    botId = await openBot(page, name, undefined, 'claude')
    await claudeStatusline(12, 42)
    await addWork(page, botId, 'Audit the repo', HOLD)
    const details = await openDetailsFromCapsule(page)
    await openThread(details, row(details, 'Threads', 'Audit the repo'))
    const header = threadStatus(details)
    const ring = header.getByTestId('thread-usage')
    await expect(ring).toHaveText('42')
    // The status row's own pointer rule lets the ring take clicks in the panel's top chrome, at the row's right end.
    const [headerBox, ringBox] = [await header.boundingBox(), await ring.boundingBox()]
    expect(Math.abs(headerBox!.x + headerBox!.width - (ringBox!.x + ringBox!.width))).toBeLessThanOrEqual(40)
    await ring.click()
    const usage = page.getByRole('dialog', { name: 'Usage' })
    await expect(usage.getByTestId('thread-usage-plan')).toContainText('Weekly')
    await page.keyboard.press('Escape')
    await expect(usage).toHaveCount(0)
  } finally {
    // A low reading keeps later specs' Claude Code bots off the usage guard.
    await claudeStatusline(5, 5).catch(() => {})
    await restoreUsage().catch(() => {})
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a thread that asks another goes on with its answer, and the one asked works on and says who sent the message", async () => {
  const { browser, page } = await attach()
  let botId: string | undefined
  try {
    botId = await openBot(page, `Peer e2e ${Date.now()}`)
    await addWork(page, botId, 'Refactor', 'HOLD:peer')
    await addWork(page, botId, 'OAuth', 'PEERQ:Refactor;')

    const details = await openDetailsFromCapsule(page)
    // Refactor answers from its side of their conversation, its own turn going on meanwhile.
    await expect.poll(() => statuses(page, botId!), { timeout: 20_000 }).toEqual({ Refactor: 'working', OAuth: 'done' })
    const thread = await openThread(details, row(details, 'Threads', 'Refactor'))
    await expect(await shownTalks(thread, 'OAuth')).toHaveCount(1)
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-peer'), '')
    await expect.poll(() => statuses(page, botId!), { timeout: 20_000 }).toEqual({ Refactor: 'done', OAuth: 'done' })
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('a working task shows in the capsule and on Details, opens its thread in the panel, and stops once asked', async () => {
  const { browser, page } = await attach()
  const name = `Work e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Audit the repo', HOLD)

    // One working task and nothing waiting: what it does (or its title), and the time counting beside it.
    await expect(capsule(page)).toContainText('Work ·')
    await expect(capsule(page)).toContainText(/\d+:\d\d/)
    await expect(capsule(page)).not.toContainText('1 working')
    // As wide as the composer under it.
    const [above, below] = await Promise.all([capsule(page).boundingBox(), page.locator('.composer-surface').boundingBox()])
    expect(Math.abs(above!.x - below!.x)).toBeLessThanOrEqual(1)
    expect(Math.abs(above!.width - below!.width)).toBeLessThanOrEqual(1)
    // The chat itself is free: the roster row counts its work.
    await expect(page.locator('.roster-row', { hasText: name })).toContainText('1 working')
    // And it answers: a message typed under the capsule gets its reply while the task is worked on.
    await typeMessage(page, 'are you there?')
    await expect(page.locator('.transcript')).toContainText('reply: are you there?')
    await expect(capsule(page)).toBeVisible()

    // The capsule opens Details: what the bot does, with how it is set up on Settings.
    const details = await openDetailsFromCapsule(page)
    const working = row(details, 'Threads', 'Audit the repo')
    await expect(working).toHaveAttribute('data-work-status', 'working')
    await expect(working).toContainText(/\d+:\d\d/)
    // One thread runs and nothing caps them (the default), so there are no free rows. Nothing waits, so there is no box.
    await expect(section(details, 'Threads')).toContainText('1 / ∞')
    await expect(section(details, 'Threads').locator('.work-row.free')).toHaveCount(0)
    await expect(section(details, 'Event box')).toHaveCount(0)
    await expect(section(details, 'Recent')).toHaveCount(0)
    await expect(details.locator('.model-picker-field')).toHaveCount(0)

    // A working row opens its thread in the panel, in the chat's form, not in a dialog: its tab named by the task, its
    // status and time on top, what it was told folded under one line, and the chat's box to write to it, which stops
    // it while empty and shows the agent it runs on. The chat stays beside it.
    const thread = await openThread(details, working)
    await expect(shownTab(details)).toHaveAttribute('title', 'Audit the repo')
    const header = threadStatus(details)
    await expect(header).toContainText('Working')
    await expect(header).toContainText(/\d+:\d\d/)
    // The status runs across the top, so what a click reaches (pull request, usage ring, plan) ends at its right.
    const [headerBox, threadBox] = [await header.boundingBox(), await thread.boundingBox()]
    expect(headerBox!.width).toBeGreaterThan(threadBox!.width * 0.8)
    await expect(thread.getByRole('button', { name: 'Stop', exact: true })).toBeVisible()
    // The model chip switches this thread's model only, and the bot keeps its own. Its rail starts with the agent it
    // runs on (a custom command here), then the installed agents' logins it can move to.
    const chip = thread.locator('.composer-toolbar .thread-option[title="Model"]')
    await chip.click()
    const panel = page.locator('.model-picker')
    const seats = panel.locator('.model-picker-agent:not(.model-picker-add)')
    await expect(seats.first()).toHaveAttribute('aria-label', 'Custom command')
    await expect(seats.first()).toHaveAttribute('aria-pressed', 'true')
    // Its footer is the chat's: a permission menu that changes this thread alone (the bot's Thread settings are off),
    // which then keeps them of its own until Use the bot's settings gives it the bot's again.
    const permissions = panel.locator('.model-picker-permissions')
    await expect(permissions).toContainText('Ask me')
    await expect(permissions).not.toHaveClass(/static/)
    await expect(panel.locator('.model-picker-footer.locked')).toHaveCount(0)
    await permissions.click()
    await page.getByRole('menuitemradio', { name: 'Approve automatically' }).click()
    const permissionsOf = async () => (await botState(page, botId!)).work.find((t) => t.title === 'Audit the repo')?.permissions
    await expect.poll(permissionsOf).toEqual({ mode: 'approveAll', own: true })
    expect((await api<{ bot: { mode?: string | null } }>(page, 'updateBot', { id: botId })).bot.mode ?? null).not.toBe('approveAll')
    await chip.click()
    await expect(permissions).toContainText('Approve automatically')
    await panel.locator('.model-picker-status').getByRole('button', { name: "Use the bot's settings" }).click()
    await expect.poll(async () => (await permissionsOf())?.own ?? false).toBe(false)
    await chip.click()
    await expect(permissions).toContainText('Ask me')
    await expect(panel.locator('.model-picker-status')).toHaveCount(0)
    // An agent the computer doesn't have is refused, and the thread stays where it is.
    const audit = async () => (await botState(page, botId!)).work.find((t) => t.title === 'Audit the repo')!
    const { id: auditId, model: before } = await audit()
    const body = { botId, taskId: auditId, model: { id: null, options: {} }, backend: 'no-such-agent' }
    const refused = await page.evaluate(async (body) => {
      const host = (window as unknown as { codync: { host: { snapshot(): Promise<{ local?: { baseURL: string; token: string } }>; call(...a: unknown[]): Promise<unknown> } } }).codync.host
      const local = (await host.snapshot()).local!
      return host.call(local.baseURL, local.token, 'setThreadModel', body, 30_000).then(() => '', (e: unknown) => JSON.stringify(e) + String((e as Error)?.message))
    }, body)
    expect(refused).toContain('unknown backend')
    expect((await audit()).model).toEqual(before)
    await panel.getByRole('combobox', { name: 'Search models' }).fill('e2e-thread-model')
    await panel.getByRole('option', { name: /e2e-thread-model/ }).click()
    // A quick second pick is saved after the first, and the chip shows it all along.
    await panel.getByRole('combobox', { name: 'Search models' }).fill('e2e-thread-model-2')
    await panel.getByRole('option', { name: /e2e-thread-model-2/ }).click()
    await expect(chip).toContainText('e2e-thread-model-2')
    await expect.poll(async () => (await botState(page, botId!)).work.find((t) => t.title === 'Audit the repo')?.model?.id).toBe('e2e-thread-model-2')
    await expect(chip).toContainText('e2e-thread-model-2')
    expect((await api<{ bot: { model?: string | null } }>(page, 'updateBot', { id: botId })).bot.model ?? null).not.toBe('e2e-thread-model-2')
    await page.keyboard.press('Escape')
    await expect(thread.locator('.conversation-capsule')).toHaveText(name)
    await expectCenteredRecords(thread.locator('.conversation-capsule'))
    await shoot(thread.locator('.transcript-content'), test.info().outputPath('single-records.png'))
    await expect(thread.locator('.work-thread-told')).toHaveCount(0)
    await expect(thread.locator('.transcript')).not.toContainText(HOLD)
    await expect(thread.getByRole('textbox', { name: 'Message this thread' })).toBeVisible()
    const chat = page.locator('.transcript:not(.thread-chat .transcript)')
    await expect(chat).toContainText('reply: are you there?')
    await expect(chat.locator('.work-thread-told')).toHaveCount(0)
    // Back returns to Details, where the row still is.
    await closeThread(details)
    await expect(working).toHaveAttribute('data-work-status', 'working')

    // The capsule's Stop asks once.
    await capsule(page).getByRole('button', { name: 'Stop' }).click()
    const ask = page.getByRole('alertdialog')
    await expect(ask).toContainText('Stop this task?')
    await expect(ask).toContainText('What it already changed stays.')
    await ask.getByRole('button', { name: 'Cancel' }).click()
    await expect(capsule(page)).toBeVisible()
    await capsule(page).getByRole('button', { name: 'Stop' }).click()
    await ask.getByRole('button', { name: 'Stop' }).click()
    await expect(capsule(page)).toHaveCount(0)
    await expect(row(details, 'Recent', 'Audit the repo')).toHaveAttribute('data-work-status', 'stopped')
    await expect(section(details, 'Threads')).toHaveCount(0)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('a message to a working thread waits with Send now and Remove, and one to a done task reopens it', async () => {
  const { browser, page } = await attach()
  const name = `Work thread e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Audit the repo', HOLD)
    await addWork(page, botId, 'Quick look', 'nothing to wait for')
    await expect.poll(async () => (await statuses(page, botId!))['Quick look']).toBe('done')

    // The thread's turn runs, so what is written to it waits: the chat's bubble, with Send now and Remove.
    const details = await openDetailsFromCapsule(page)
    const thread = await openThread(details, row(details, 'Threads', 'Audit the repo'))
    await typeInThread(details, 'also check the tests')
    const waiting = thread.locator('.work-thread-mine', { hasText: 'also check the tests' })
    await expect(waiting).toHaveAttribute('data-message-status', 'queued')
    await expect(waiting.getByRole('button', { name: 'Send now', exact: true })).toBeVisible()
    await waiting.getByRole('button', { name: 'Remove', exact: true }).click()
    await expect(waiting).toHaveCount(0)
    // Taken back, it changed nothing: the task works on, and the bot's chat never had the message.
    expect((await statuses(page, botId))['Audit the repo']).toBe('working')
    await expect(page.locator('.transcript:not(.thread-chat .transcript)')).not.toContainText('also check the tests')

    // A picture goes with a message, waits with it as a preview, and Remove takes both back.
    await expect(thread.getByRole('button', { name: 'Add files', exact: true })).toBeVisible()
    await dropImageInThread(details, 'shot.png')
    await typeInThread(details, 'see this')
    const withPicture = thread.locator('.work-thread-mine', { hasText: 'see this' })
    await expect(withPicture).toHaveAttribute('data-message-status', 'queued')
    await expect(withPicture.locator('.attachment-image-button img')).toBeVisible()
    await withPicture.getByRole('button', { name: 'Remove', exact: true }).click()
    await expect(withPicture).toHaveCount(0)
    await closeThread(details)

    // A done task's thread takes a message too: the thread answers it, in the same session.
    const done = row(details, 'Recent', 'Quick look')
    await expect(done).toHaveAttribute('data-work-status', 'done')
    await openThread(details, done)
    await expect(shownTab(details)).toHaveAttribute('title', 'Quick look')
    await typeInThread(details, 'look again')
    await expect(thread.locator('.work-thread-mine', { hasText: 'look again' })).toBeVisible()
    await expect(thread).toContainText(/Thread look again: (same session|picked up)/)
    // While the turn a message started runs, the task is a thread again: working, back under Threads.
    await expect.poll(async () => (await statuses(page, botId!))['Quick look']).toBe('done')
    // A picture alone to the done task reopens it too, and shows in its transcript.
    await dropImageInThread(details, 'more.png')
    await threadPanel(details).getByRole('textbox', { name: 'Message this thread' }).press('Enter')
    await expect(thread.locator('.work-thread-mine .attachment-image-button img')).toBeVisible()
    // The thread answers it in a turn of its own (the agent answers each message `Thread …`).
    await expect.poll(async () => (await thread.locator('.chat-row').allInnerTexts()).join('\n').match(/Thread /g)?.length ?? 0).toBe(2)
    await expect.poll(async () => (await statuses(page, botId!))['Quick look']).toBe('done')
    await typeInThread(details, 'once more HOLD:again')
    await expect(threadStatus(details)).toContainText('Working')
    await closeThread(details)
    await expect(row(details, 'Threads', 'Quick look')).toHaveAttribute('data-work-status', 'working')
    await expect(row(details, 'Recent', 'Quick look')).toHaveCount(0)
    await expect(section(details, 'Threads')).toContainText('2 / ∞')

    // The two direct follow-ups stayed in the thread. Wait for the independent task's report
    // before counting the reports so an asynchronous round trip can't make the check pass early.
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-e2e'), '')
    const chat = page.locator('.transcript:not(.thread-chat .transcript)')
    await expect(chat).toContainText('Relayed: Report Quick look')
    await expect(chat).toContainText('Relayed: Report Audit the repo')
    await expect(chat).not.toContainText('Relayed: Thread')
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("what the thread puts in the chat is answered in its open thread too, and a routine's run takes messages", async () => {
  const { browser, page } = await attach()
  const name = `Work thread card e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Quick look', 'nothing to wait for')
    await expect.poll(async () => (await statuses(page, botId!))['Quick look']).toBe('done')
    const details = await openDetails(page, 'Details')

    // What the user writes may need them again: the thread's card is the chat's own, shown and answered in the thread
    // as in the chat.
    const thread = await openThread(details, row(details, 'Recent', 'Quick look'))
    await typeInThread(details, `which one? ASK ${HOLD}`)
    const card = thread.locator('.decision-card', { hasText: 'Which?' })
    await expect(card).toBeVisible()
    await expect(threadStatus(details)).toContainText('Needs you')
    await card.locator('.decision-option', { hasText: 'A' }).click()
    await expect(threadStatus(details)).toContainText('Working')
    await closeThread(details)

    // A routine's run is a thread like any other: it takes the user's messages.
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId, name: 'Digest', instruction: HOLD, triggers: [{ type: 'webhook' }] })
    await api(page, 'runRoutine', { botId, id: routine.id })
    const run = await openThread(details, row(details, 'Threads', 'Digest'))
    await expect(run.locator('.work-thread-read-only')).toHaveCount(0)
    await typeInThread(details, 'skip staging tonight')
    await expect(run.getByText('skip staging tonight')).toBeVisible()
    // Its thread is told the user may write to it while it runs.
    const prompts = () => readFileSync(join(sandbox().home, 'bots', botId!, 'workspace', 'prompts.jsonl'), 'utf8')
    await expect.poll(() => prompts().includes('The user may also write to you here while you run')).toBe(true)
    // And it is renamed from its row's menu as any thread is.
    const runId = (await botState(page, botId)).work.find((t) => t.title === 'Digest')!.id
    await openPage(page, 'Threads')
    await page.locator('aside.sidebar [data-thread-row="Digest"]').first().click({ button: 'right' })
    await page.locator('.anchored-panel[data-open]').getByRole('menuitem', { name: 'Rename', exact: true }).click()
    const rename = page.getByRole('alertdialog', { name: 'Rename thread' })
    await rename.getByRole('textbox', { name: 'Thread name' }).fill('Digest tonight')
    await rename.getByRole('button', { name: 'Save', exact: true }).click()
    await expect.poll(async () => (await botState(page, botId!)).work.find((t) => t.id === runId)?.title).toBe('Digest tonight')
  } finally {
    await openPage(page, 'Bots').catch(() => {})
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('with one thread at once the next tasks wait, and First and Drop change the line', async () => {
  const { browser, page } = await attach()
  const name = `Work line e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name, 1)
    await addWork(page, botId, 'First job', HOLD)
    await addWork(page, botId, 'Second job', HOLD)
    await addWork(page, botId, 'Third job', HOLD)

    await expect(capsule(page)).toContainText(/Work ·\s*1 working · 2 waiting/)
    await expect(page.locator('.roster-row', { hasText: name })).toContainText('1 working · 2 waiting')

    const details = await openDetailsFromCapsule(page)
    await expect(row(details, 'Threads', 'First job')).toHaveAttribute('data-work-status', 'working')
    await expect(section(details, 'Threads')).toContainText('1 / 1')
    await expect(section(details, 'Threads').locator('.work-row.free')).toHaveCount(0)
    // The box counts what waits and numbers it in the order it will be taken.
    await expect(section(details, 'Event box').locator('.work-section-count')).toHaveText('2')
    const waiting = section(details, 'Event box').locator('.work-row')
    await expect(waiting).toHaveText([/^1Second job.*Next up/, /^2Third job.*1 ahead/])
    // The first in line has no First; each row has Drop.
    await expect(waiting.nth(0).getByRole('button', { name: 'First', exact: true })).toHaveCount(0)

    // A task that waits has no thread to open: its row shows what it was given, and what was said since.
    await api(page, 'send', { botId, text: 'UPDATE Third job|the API page too' })
    await expect(page.locator('.transcript')).toContainText('Updated:')
    await waiting.nth(1).locator('.work-row-open').click()
    const words = page.getByRole('dialog')
    await expect(words.getByTestId('task-brief')).toContainText(HOLD)
    await expect(words.getByTestId('task-later')).toContainText(name)
    await expect(words.getByTestId('task-later')).toContainText('the API page too')
    await page.screenshot({ path: test.info().outputPath('waiting-details.png') })
    await page.keyboard.press('Escape')
    await expect(words).toHaveCount(0)

    await hoverAction(waiting.nth(1), 'First')
    await expect(waiting).toHaveText([/^1Third job.*Next up/, /^2Second job.*1 ahead/])
    await expect(row(details, 'Threads', 'First job')).toHaveAttribute('data-work-status', 'working')

    await hoverAction(row(details, 'Event box', 'Second job'), 'Drop')
    await expect(waiting).toHaveText([/Third job/])
    await expect(capsule(page)).toContainText('1 working · 1 waiting')
    expect(await statuses(page, botId)).toEqual({ 'First job': 'working', 'Third job': 'waiting' })
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('with Unlimited threads at once every task starts: Threads counts n / ∞, with no Free rows and nothing waiting', async () => {
  const { browser, page } = await attach()
  const name = `Work unlimited e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await api(page, 'updateBot', { id: botId, maxThreads: null })
    expect((await botState(page, botId)).maxThreads).toBe(null)
    for (const job of ['First job', 'Second job', 'Third job', 'Fourth job']) await addWork(page, botId, job, HOLD)

    await expect.poll(async () => Object.values(await statuses(page, botId!))).toEqual(['working', 'working', 'working', 'working'])
    const details = await openDetailsFromCapsule(page)
    await expect(section(details, 'Threads')).toContainText('4 / ∞')
    await expect(section(details, 'Threads').locator('.work-row.free')).toHaveCount(0)
    await expect(section(details, 'Event box')).toHaveCount(0)
    await expect(details.getByRole('button', { name: 'Cut in' })).toHaveCount(0)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a routine's next runs wait for the one under way without keeping a free thread from the bot's other task", async () => {
  const { browser, page } = await attach()
  const name = `Work held runs e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // Both threads busy, so the routine's runs queue up in the box ahead of the bot's other task.
    botId = await openBot(page, name, 2)
    await addWork(page, botId, 'First job', 'HOLD:busy')
    await addWork(page, botId, 'Second job', 'HOLD:busy')
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId, name: 'Digest', instruction: HOLD, triggers: [{ type: 'webhook' }] })
    await api(page, 'runRoutine', { botId, id: routine.id })
    await api(page, 'runRoutine', { botId, id: routine.id })
    await expect.poll(async () => (await botState(page, botId!)).work.filter((t) => t.title === 'Digest').length).toBe(2)
    await addWork(page, botId, 'Side job', HOLD)

    // Both threads free up: the first run takes one, the next run waits for it, and the other task takes the second.
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-busy'), '')
    await expect.poll(async () => (await statuses(page, botId!))['Side job']).toBe('working')
    const runs = (await botState(page, botId)).work.filter((t) => t.title === 'Digest').map((t) => t.status)
    expect(runs.sort()).toEqual(['waiting', 'working'])
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a thread the user started runs outside the limit and never gives way: the cut-in ask lists only the bot's own working tasks", async () => {
  const { browser, page } = await attach()
  const name = `Work cut-in seat e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name, 1)
    await api(page, 'startThread', { botId, text: `Mine ${HOLD}` })
    await addWork(page, botId, 'Long job', HOLD)
    await addWork(page, botId, 'Urgent job', HOLD)
    await expect.poll(() => statuses(page, botId!)).toEqual({ [`Mine ${HOLD}`]: 'working', 'Long job': 'working', 'Urgent job': 'waiting' })

    const details = await openDetailsFromCapsule(page)
    // The user's thread runs outside the limit: under Threads with an info button that says so, holding no seat.
    const mine = row(details, 'Threads', 'Mine')
    await expect(mine).toBeVisible()
    // Its card is the dashed one, below the seats' solid card.
    await expect(mine.locator('xpath=..')).toHaveClass(/outlined-card dashed/)
    await expect(row(details, 'Threads', 'Long job').locator('xpath=..')).not.toHaveClass(/dashed/)
    // In light and dark alike its dashes show in the border colour.
    for (const scheme of ['light', 'dark'] as const) {
      await page.emulateMedia({ colorScheme: scheme })
      const outline = await mine.locator('xpath=..').evaluate((el) => { const css = getComputedStyle(el); return { borderTopStyle: css.borderTopStyle, borderTopColor: css.borderTopColor } })
      expect(outline.borderTopStyle).toBe('dashed')
      expect(outline.borderTopColor).not.toBe('rgba(0, 0, 0, 0)')
      await shoot(section(details, 'Threads'), test.info().outputPath(`outside-${scheme}.png`))
    }
    await page.emulateMedia({ colorScheme: null })
    await expect(row(details, 'Threads', 'Long job').getByRole('button', { name: 'Outside the thread limit' })).toHaveCount(0)
    await mine.getByRole('button', { name: 'Outside the thread limit' }).click()
    await expect(page.locator('.outside-info')).toContainText("doesn't take one of the bot's seats")
    await page.keyboard.press('Escape')
    await expect(page.locator('.outside-info')).toHaveCount(0)
    await expect(details.locator('.details-section-title', { hasText: /^Outside the limit$/ })).toHaveCount(0)
    await expect(section(details, 'Threads').locator('.work-section-count')).toHaveText('1 / 1')
    await row(details, 'Event box', 'Urgent job').getByRole('button', { name: 'Cut in' }).click()
    const ask = page.getByRole('alertdialog')
    await expect(ask.locator('.cut-in-pick')).toHaveText([/Long job/])
    await ask.getByRole('button', { name: 'Cancel' }).click()
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('the first in line cuts in once the working task to give way is picked', async () => {
  const { browser, page } = await attach()
  const name = `Work cut-in e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name, 1)
    await addWork(page, botId, 'Long job', HOLD)
    await addWork(page, botId, 'Urgent job', HOLD)

    const details = await openDetailsFromCapsule(page)
    const urgent = row(details, 'Event box', 'Urgent job')
    await urgent.getByRole('button', { name: 'Cut in' }).click()
    const ask = page.getByRole('alertdialog')
    await expect(ask).toContainText('Let "Urgent job" cut in')
    await expect(ask).toContainText('Every thread is busy. Pick the task that gives way: its thread closes and the task starts again later.')
    await expect(ask.locator('.cut-in-pick')).toHaveText([/Long job/])
    await ask.getByRole('button', { name: 'Cancel' }).click()
    expect(await statuses(page, botId)).toEqual({ 'Long job': 'working', 'Urgent job': 'waiting' })

    await urgent.getByRole('button', { name: 'Cut in' }).click()
    await ask.locator('.cut-in-pick', { hasText: 'Long job' }).click()
    await expect(ask).toHaveCount(0)
    await expect(row(details, 'Threads', 'Urgent job')).toHaveAttribute('data-work-status', 'working')
    // What gave way is first in line again, and says why it waits.
    await expect(row(details, 'Event box', 'Long job')).toContainText('Was cut in on; starts again')
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a task's approval card in the chat says it comes from the bot's work, and its row opens its thread, where it's answered", async () => {
  const { browser, page } = await attach()
  const name = `Work card e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Run the suite', 'PERMISSION first')

    const card = page.locator('.permission-card')
    await expect(card).toContainText('Work · Run the suite')
    await expect(capsule(page)).toContainText(/Work ·\s*Needs you/)
    await expect(page.locator('.roster-row', { hasText: name })).toContainText('Needs you')

    // On Details it leads Threads with what the card asks, and opens its thread, which shows the card.
    const details = await openDetailsFromCapsule(page)
    const asking = row(details, 'Threads', 'Run the suite')
    await expect(asking).toHaveAttribute('data-work-status', 'needsYou')
    await expect(asking).toContainText(ASKS)
    const thread = await openThread(details, asking)

    // Answered there like any card; the task then finishes, and its report comes back as the bot's message.
    await thread.locator('.permission-card').getByRole('button', { name: 'Allow', exact: true }).click()
    await expect(capsule(page)).toHaveCount(0)
    await closeThread(details)
    await expect(page.locator('.transcript')).toContainText('Relayed:')
    const done = row(details, 'Recent', 'Run the suite')
    await expect(done).toHaveAttribute('data-work-status', 'done')
    await expect(done).toContainText('Done')
    await expect(done.getByRole('button', { name: 'Try again' })).toHaveCount(0)
    // An ended task is dropped like a waiting one.
    await hoverAction(done, 'Drop')
    await expect(section(details, 'Recent')).toHaveCount(0)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a thread's agent sign-in is asked in the chat, its row opens its thread with the card, and the task goes on once signed in", async () => {
  const { browser, page } = await attach()
  const name = `Work sign-in e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // As Kimi Code, an agent the host knows by name, so the sign-in its thread needs gets a card.
    botId = await openBot(page, name, undefined, 'kimi')
    await addWork(page, botId, 'Log in', 'SIGNIN')

    const card = page.locator('.request-card', { hasText: 'Work · Log in' })
    await expect(card).toContainText('Kimi Code')
    await expect(capsule(page)).toContainText(/Work ·\s*Needs you/)

    // On Details its row says which agent to sign in to, and opens its thread, which shows the card.
    const details = await openDetailsFromCapsule(page)
    const asking = row(details, 'Threads', 'Log in')
    await expect(asking).toHaveAttribute('data-work-status', 'needsYou')
    await expect(asking).toContainText('Needs Kimi Code sign-in')
    const thread = await openThread(details, asking)
    await expect(thread.locator('.request-card', { hasText: 'Kimi Code' })).toBeVisible()
    await closeThread(details)

    // A turn of the agent that ends well says it's signed in: the task's message goes out again, to the same thread,
    // whose agent starts again first (as slow as in `threadAsks`).
    await api(page, 'send', { botId, text: 'hello' })
    await expect(card).toContainText('Signed in')
    await expect(page.locator('.transcript')).toContainText('Relayed:', { timeout: 30_000 })
    await expect(row(details, 'Recent', 'Log in')).toHaveAttribute('data-work-status', 'done')
    // The new agent process (the old one kept the old sign-in) went on in the thread's session.
    const tries = threadPrompts(botId, 'Log in')
    expect(tries).toHaveLength(2)
    expect(tries[1].session).toBe(tries[0].session)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('when the fallback is signed out too, the row names the sign-in that sends the work again and opens its thread', async () => {
  const { browser, page } = await attach()
  const name = `Work two sign-ins e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // Kimi Code with a Qwen Code fallback (no other spec uses it: it rests signed out after this), both the scripted
    // agent, and every thread turn asks to sign in. Neither rests from an earlier run (a rest is the computer's, for an
    // hour): Switch back ends a bot's own agent's.
    await endRest(page, 'qwen')
    await endRest(page, 'kimi')
    botId = await openBot(page, name, undefined, 'kimi')
    await api(page, 'updateBot', { id: botId, fallbacks: [{ backend: 'qwen', command: fixtureCommand(workAgent), model: null, modelOptions: {} }] })
    const signedOut = join(sandbox().home, 'bots', botId, 'workspace', 'thread-signedout')
    writeFileSync(signedOut, '')
    await addWork(page, botId, 'Two sign-ins', 'anything')

    // Two sign-in cards: Kimi Code's holds the task's message, Qwen Code's is newer.
    const cards = page.locator('.request-card', { hasText: 'Work · Two sign-ins' })
    await expect(cards).toHaveCount(2)
    const kimi = cards.filter({ hasText: 'Kimi Code' })
    await expect(cards.filter({ hasText: 'Qwen Code' })).toHaveCount(1)

    // The row names Kimi Code, whose sign-in sends the work again, and opens its thread, which shows the cards.
    const details = await openDetailsFromCapsule(page)
    const asking = row(details, 'Threads', 'Two sign-ins')
    await expect(asking).toHaveAttribute('data-work-status', 'needsYou')
    await expect(asking).toContainText('Needs Kimi Code sign-in')
    const thread = await openThread(details, asking)
    await expect(thread.locator('.request-card', { hasText: 'Kimi Code' })).toBeVisible()
    await closeThread(details)

    // Signed in to Kimi Code (a turn of it ends well), the task goes on once its thread's agent has started again.
    unlinkSync(signedOut)
    await api(page, 'send', { botId, text: 'hello' })
    await expect(kimi).toContainText('Signed in')
    await expect(row(details, 'Recent', 'Two sign-ins')).toHaveAttribute('data-work-status', 'done', { timeout: 30_000 })
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a thread's choice card and the file it shares say they come from the bot's work, and a message in its thread answers it", async () => {
  const { browser, page } = await attach()
  const name = `Work choice e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    // The fixture's thread asks `Which?` with the choices A and B, then sends a file.
    await addWork(page, botId, 'Pick one', 'ASK then SHARE')
    await threadAsks(page, botId, 'Pick one')

    const card = page.locator('.decision-card', { hasText: 'Which?' })
    await expect(card).toContainText('Work · Pick one')
    // No row for the user's own words: a typed message is for the bot in the chat, not the thread.
    await expect(card.locator('.decision-own')).toHaveCount(0)
    await expect(capsule(page)).toContainText(/Work ·\s*Needs you/)
    await typeMessage(page, 'are you there?')
    await expect(page.locator('.transcript')).toContainText('reply: are you there?')
    await expect(card.locator('.decision-option')).toHaveCount(2)

    // Its row on Details says what the card asks and opens its thread, where it is answered.
    const details = await openDetailsFromCapsule(page)
    const asking = row(details, 'Threads', 'Pick one')
    await expect(asking).toHaveAttribute('data-work-status', 'needsYou')
    await expect(asking).toContainText('Which?')
    const thread = await openThread(details, asking)

    // A message in the thread answers the card in the user's own words: it closes, and the task no longer needs them.
    await typeInThread(details, 'go with A, but keep it small')
    const answered = thread.locator('.decision-card', { hasText: 'Which?' })
    await expect(answered.locator('.decision-outcome')).toHaveText('go with A, but keep it small')
    await expect(answered.locator('.decision-option')).toHaveCount(0)
    await closeThread(details)
    await expect(card.locator('.decision-outcome')).toHaveText('go with A, but keep it small')
    // The file the thread shares afterwards is the bot's message, marked the same way.
    await expect(page.locator('.message.agent', { has: page.locator('.file-message') }).locator('.thread-line')).toHaveText('Work · Pick one')
    await expect(capsule(page)).toHaveCount(0)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("an option pressed on a working thread's card waits on that card, in the chat and in the thread, and is no message there", async () => {
  const { browser, page } = await attach()
  const name = `Work choice waits e2e ${Date.now()}`
  const waits = 'The bot reads it once this turn ends'
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    // The thread asks `Which?` and works on; its agent takes nothing into a running turn.
    await addWork(page, botId, 'Pick one', `ASK ${HOLD}`)
    const card = page.locator('.transcript:not(.thread-chat .transcript) .decision-card', { hasText: 'Which?' })
    await card.getByRole('button', { name: 'B', exact: true }).click()
    await expect(card.locator('.decision-outcome')).toHaveText('B')
    await expect(card).toContainText(waits)

    const details = await openDetailsFromCapsule(page)
    const thread = await openThread(details, row(details, 'Threads', 'Pick one'))
    await expect(thread.locator('.decision-card', { hasText: 'Which?' })).toContainText(waits)
    // What the user writes there after it is the only message that waits.
    await typeInThread(details, 'and the docs')
    const queued = thread.locator('.work-thread-mine[data-message-status="queued"]')
    await expect(queued).toHaveCount(1)
    await expect(queued).toContainText('and the docs')

    // Its turn ends by itself: the thread reads the option, then the message.
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-e2e'), '')
    await expect(thread).toContainText('Thread B: same session')
    await expect(thread).toContainText('Thread and the docs: same session')
    await expect(queued).toHaveCount(0)
    await expect(card).not.toContainText(waits)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a rewind that takes a thread's waiting card out of the chat leaves no Needs you behind, and the thread goes on", async () => {
  const { browser, page } = await attach()
  const name = `Work rewind e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Ask then rest', 'ASK')
    await threadAsks(page, botId, 'Ask then rest')
    const card = page.locator('.decision-card', { hasText: 'Which?' })
    await expect(card).toContainText('Work · Ask then rest')
    const bot = page.locator('.roster-row', { hasText: name })
    await expect(bot.locator('[data-dot]')).toHaveAttribute('data-dot', 'needsYou')
    await expect(capsule(page)).toContainText(/Work ·\s*Needs you/)
    const details = await openDetailsFromCapsule(page)
    await expect(row(details, 'Threads', 'Ask then rest')).toHaveAttribute('data-work-status', 'needsYou')

    // Rewound to the message that added the task: the card goes, and with it what needed the user (#847). The thread,
    // which rested on the answer, hears that none comes, goes on without one and reports.
    await rewindToAdd(page, botId, 'Ask then rest')
    await expect(card).toHaveCount(0)
    await expect(page.locator('.transcript')).toContainText('Relayed: Report without an answer')
    await expect(row(details, 'Recent', 'Ask then rest')).toHaveAttribute('data-work-status', 'done')
    await expect(capsule(page)).toHaveCount(0)
    await expect(bot.locator('[data-dot]')).toHaveCount(0)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a rewind that takes a thread's waiting approval refuses its call, so the thread goes on and reports", async () => {
  const { browser, page } = await attach()
  const name = `Work rewind approval e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Run the suite', 'PERMISSION PERM_DENY')
    await threadAsks(page, botId, 'Run the suite')
    const card = page.locator('.permission-card')
    await expect(card).toContainText('Work · Run the suite')

    // No one can answer the card once the rewind took it: its thread hears No instead of waiting on it for good.
    await rewindToAdd(page, botId, 'Run the suite')
    await expect(card).toHaveCount(0)
    await expect(page.locator('.transcript')).toContainText(/Relayed: Report Run the suite: .*refused/)
    await expect(capsule(page)).toHaveCount(0)
    await expect(page.locator('.roster-row', { hasText: name }).locator('[data-dot]')).toHaveCount(0)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('a working row stops once asked, and a stopped task tries again', async () => {
  const { browser, page } = await attach()
  const name = `Work stop e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Audit the repo', HOLD)

    const details = await openDetailsFromCapsule(page)
    await hoverAction(row(details, 'Threads', 'Audit the repo'), 'Stop')
    const ask = page.getByRole('alertdialog')
    await expect(ask).toContainText('Stop this task?')
    await ask.getByRole('button', { name: 'Cancel' }).click()
    await expect(row(details, 'Threads', 'Audit the repo')).toHaveAttribute('data-work-status', 'working')
    await hoverAction(row(details, 'Threads', 'Audit the repo'), 'Stop')
    await ask.getByRole('button', { name: 'Stop' }).click()

    const stopped = row(details, 'Recent', 'Audit the repo')
    await expect(stopped).toHaveAttribute('data-work-status', 'stopped')
    // Nothing is live or waiting: no threads, and no free rows.
    await expect(section(details, 'Threads')).toHaveCount(0)
    await expect(capsule(page)).toHaveCount(0)

    await stopped.getByRole('button', { name: 'Try again' }).click()
    await expect(row(details, 'Threads', 'Audit the repo')).toHaveAttribute('data-work-status', 'working')
    await expect(section(details, 'Recent')).toHaveCount(0)
    await expect(capsule(page)).toBeVisible()
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("the Threads page groups every bot's work as chosen, shows a thread beside the list and starts one", async () => {
  const { browser, page } = await attach()
  // It picks a grouping in the list's menu, which the sandbox keeps after the run.
  const restorePrefs = await keepPrefs(page, ['threadsGroup'])
  const name = `Work all e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const dot = page.locator('.nav-rail').getByRole('button', { name: 'Threads', exact: true }).locator('[data-dot]')
    const others = await dot.count()
    botId = await openBot(page, name, 1)
    await addWork(page, botId, 'Long job', HOLD)
    await addWork(page, botId, 'Next job', HOLD)
    // The rail counts nothing, and work a bot added never notifies (docs/design/notification-dots.md).
    if (!others) await expect(dot).toHaveCount(0)

    await openPage(page, 'Threads')
    const list = page.locator('aside.sidebar')
    // New thread is the header's +; grouped by bot (the list's options), a group per bot.
    await expect(page.locator('.sidebar-header').getByRole('button', { name: 'New thread', exact: true })).toBeVisible()
    await page.locator('.sidebar-header .computer-filter').click()
    const byBot = page.getByRole('menuitemradio', { name: 'Group by bot', exact: true })
    if ((await byBot.getAttribute('aria-checked')) !== 'true') await byBot.click()
    await page.keyboard.press('Escape')
    const section = list.getByRole('group', { name, exact: true })
    const thread = (title: string) => section.locator(`[data-thread-row="${title}"]`)
    await expect(section.locator('[data-thread-row]')).toHaveCount(2)
    await expect(thread('Long job')).toHaveAttribute('data-work-status', 'working')
    await expect(thread('Next job')).toHaveAttribute('data-work-status', 'waiting')
    // Each row starts with the coding agent's icon (a custom command's is the terminal), a waiting one's too.
    for (const title of ['Long job', 'Next job']) await expect(thread(title).locator('.thread-agent > *')).toHaveCount(1)

    // Search in the header finds a thread by its bot's name (one waiting has none yet) and picks it in the list.
    await page.locator('.sidebar-header').getByRole('button', { name: 'Search', exact: true }).click()
    await page.getByRole('dialog').getByRole('combobox', { name: 'Search', exact: true }).fill(name)
    await expect(page.getByRole('dialog').getByRole('option')).toHaveText([/^Long job/])
    await page.keyboard.press('Enter')
    await expect(page.getByRole('dialog')).toHaveCount(0)
    await expect(thread('Long job')).toHaveClass(/selected/)

    // A row of an item a task has shows its thread beside the list, in the chat's form: its title and status in the
    // window's bar, the chat's message box under its messages.
    await thread('Long job').click()
    const header = page.locator('.window-bar')
    const shown = page.locator('.thread-chat')
    await expect(header).toContainText('Long job')
    await expect(header).toContainText('Working')
    await expect(shown.getByRole('textbox')).toHaveAttribute('aria-placeholder', 'Message this thread')

    // The empty box stops what works there. What ends stays in its group, and its thread stays open.
    await shown.getByRole('button', { name: 'Stop', exact: true }).click()
    await page.getByRole('alertdialog').getByRole('button', { name: 'Stop', exact: true }).click()
    await expect(thread('Long job')).toHaveAttribute('data-work-status', 'stopped')
    await expect(header).toContainText('Long job')

    // The `+` on a bot's heading starts a thread with it: its message opens the thread, which shows beside the list.
    await section.locator('.thread-section-toggle').hover()
    await section.getByRole('button', { name: 'New thread', exact: true }).click()
    const start = page.locator('.new-thread')
    await expect(start).toContainText(`New thread with ${name}`)
    // What it runs on starts as the bot's own, each a chip in the box's row; how it is approved is in the model's panel.
    await expect(start.locator('.thread-option')).toHaveCount(3)
    await start.locator('.thread-option[title="Model"]').click()
    // A custom command lists no modes of its own: its permission control offers Codync's.
    const approval = page.locator('.model-picker-permissions')
    await expect(approval).toContainText('Ask me')
    await approval.click()
    await page.getByRole('menuitemradio', { name: 'Approve automatically' }).click()
    await expect(approval).toContainText('Approve automatically')
    await page.keyboard.press('Escape')
    await start.getByRole('textbox').fill('Count the files')
    await start.getByRole('textbox').press('Enter')
    // The bot's one place is taken (Next job works), but a thread the user starts takes none: it runs at once (and,
    // told nothing that holds it, is done), picked, its thread beside the list.
    await expect(thread('Count the files')).toHaveClass(/selected/)
    await expect(thread('Count the files')).toHaveAttribute('data-work-status', 'done')
    await expect(header).toContainText('Count the files')
    // Its model panel shows the approvals it was started with, its own, which it may give up for the bot's.
    await shown.locator('.composer-toolbar .thread-option[title="Model"]').click()
    await expect(approval).toContainText('Approve automatically')
    await expect(page.locator('.model-picker-status')).toContainText('Settings picked for this thread')
    await expect(page.locator('.model-picker-status').getByRole('button', { name: "Use the bot's settings" })).toBeVisible()
    await page.keyboard.press('Escape')
  } finally {
    await restorePrefs()
    await openPage(page, 'Bots').catch(() => {})
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("grouped by bot, the threads without a bot are one No bot group, whose + starts one with no bot", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  // It picks a grouping in the list's menu, which the sandbox keeps after the run.
  const restorePrefs = await keepPrefs(page, ['threadsGroup'])
  try {
    // Pick a scripted agent before opening the form on a fresh sandbox.
    if (process.platform !== 'win32') {
      await api(page, 'startThread', { text: `Grouping setup ${Date.now()}`, setup: { backend: 'devin', loginProfile: '' } })
    }
    await openPage(page, 'Threads')
    await page.locator('.sidebar-header').getByRole('button', { name: 'New thread', exact: true }).click()
    const start = page.locator('.new-thread')
    const bots = start.locator('.thread-option[title="Choose a bot"]')
    if (!(await bots.textContent())?.includes('No bot')) {
      await bots.click()
      await page.getByRole('menuitemradio', { name: 'No bot', exact: true }).click()
    }
    const title = `No bot e2e ${Date.now()}`
    await start.getByRole('textbox').fill(title)
    await start.getByRole('textbox').press('Enter')
    await expect(page.locator('.thread-chat')).toBeVisible({ timeout: 20_000 })

    await page.locator('.sidebar-header .computer-filter').click()
    const byBot = page.getByRole('menuitemradio', { name: 'Group by bot', exact: true })
    if ((await byBot.getAttribute('aria-checked')) !== 'true') await byBot.click()
    await page.keyboard.press('Escape')
    // Every computer's threads without a bot share one group.
    const list = page.locator('aside.sidebar')
    const group = list.getByRole('group', { name: 'No bot', exact: true })
    await expect(group).toHaveCount(1)
    await expect(group.locator('[data-thread-row]').first()).toHaveAttribute('data-thread-row', title)
    // Its + starts a thread with no bot.
    await group.locator('.thread-section-toggle').hover()
    await group.getByRole('button', { name: 'New thread', exact: true }).click()
    await expect(bots).toContainText('No bot')
  } finally {
    await restorePrefs()
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})

test('a new thread without a bot starts on the agent the last one did', async () => {
  test.skip(process.platform === 'win32', NO_STAND_INS)
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  try {
    // A thread without a bot on another agent than the default (the stand-in Devin, which answers at once).
    await api(page, 'startThread', { text: `Last choice e2e ${Date.now()}`, setup: { backend: 'devin', loginProfile: '' } })
    await openPage(page, 'Threads')
    await page.locator('.sidebar-header').getByRole('button', { name: 'New thread', exact: true }).click()
    const start = page.locator('.new-thread')
    const bots = start.locator('.thread-option[title="Choose a bot"]')
    if (!(await bots.textContent())?.includes('No bot')) {
      await bots.click()
      await page.getByRole('menuitemradio', { name: 'No bot', exact: true }).click()
    }
    // The next one without a bot opens on that agent.
    await expect(start).toContainText('New thread with Devin')
  } finally {
    await openPage(page, 'Bots').catch(() => {})
    await browser.close()
  }
})

test('a new thread starts with a picture: it opens with the file, read from the thread', async () => {
  const { browser, page } = await attach()
  const name = `Thread files e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await openPage(page, 'Threads')
    await page.locator('.sidebar-header').getByRole('button', { name: 'New thread', exact: true }).click()
    const start = page.locator('.new-thread')
    const chip = start.locator('.file-chips').getByRole('button', { name: 'Remove shot.png' })
    // With No bot (where it starts) the box's + is there, as in a chat; a dropped picture waits in it as a chip.
    await expect(start.getByRole('button', { name: 'Add files', exact: true })).toBeVisible()
    await start.locator('.composer').evaluate((box, pixel) => {
      const data = new DataTransfer()
      data.items.add(new File([Uint8Array.from(atob(pixel), (c) => c.charCodeAt(0))], 'shot.png', { type: 'image/png' }))
      box.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true }))
    }, PIXEL)
    await expect(chip).toBeVisible()
    // Picking a bot after it keeps the picture.
    await start.locator('.thread-option[title="Choose a bot"]').click()
    await page.getByRole('menuitemradio', { name, exact: true }).click()
    await expect(start).toContainText(`New thread with ${name}`)
    await expect(chip).toBeVisible()
    await start.getByRole('textbox').fill('Look at the picture')
    await start.getByRole('textbox').press('Enter')
    // Sent, the thread opens with the message and its picture.
    const thread = page.locator('.thread-chat')
    await expect(thread).toContainText('Look at the picture')
    await expect(thread.locator('.work-thread-mine .attachment-image-button img')).toBeVisible()
    // Sent, the picture is gone from the next new thread's box.
    await page.locator('.sidebar-header').getByRole('button', { name: 'New thread', exact: true }).click()
    await expect(start.getByRole('button', { name: 'Add files', exact: true })).toBeVisible()
    await expect(chip).toHaveCount(0)
  } finally {
    await openPage(page, 'Bots').catch(() => {})
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a thread's menu, from its … on hover or a right-click, offers what applies to it and does it", async () => {
  const { browser, page } = await attach()
  // It picks a grouping in the list's menu, which the sandbox keeps after the run.
  const restorePrefs = await keepPrefs(page, ['threadsGroup'])
  const name = `Work menu e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name, 1)
    await addWork(page, botId, 'Long job', HOLD)
    await addWork(page, botId, 'Next job', HOLD)
    await addWork(page, botId, 'Last job', HOLD)
    await openPage(page, 'Threads')
    const list = page.locator('aside.sidebar')
    await page.locator('.sidebar-header .computer-filter').click()
    const byBot = page.getByRole('menuitemradio', { name: 'Group by bot', exact: true })
    if ((await byBot.getAttribute('aria-checked')) !== 'true') await byBot.click()
    await page.keyboard.press('Escape')
    const section = list.getByRole('group', { name, exact: true })
    const item = (title: string) => section.locator('.thread-item', { has: page.locator(`[data-thread-row="${title}"]`) })
    // The open menu: one just closed fades out beside it for a moment.
    const menu = page.locator('.anchored-panel[data-open]').getByRole('menu')
    const titles = () => menu.getByRole('menuitem').allTextContents()

    // The … shows on hover, in the mark's place, and opens the menu: the last in line can go first.
    await item('Last job').hover()
    await item('Last job').getByRole('button', { name: 'More actions for Last job' }).click()
    expect(await titles()).toEqual(['Rename', 'Open chat', 'New thread', 'First', 'Copy title', 'Drop'])
    await menu.getByRole('menuitem', { name: 'First' }).click()
    // Now first in line with every place taken, it can cut in instead.
    await item('Last job').click({ button: 'right' })
    expect(await titles()).toEqual(['Rename', 'Open chat', 'New thread', 'Cut in', 'Copy title', 'Drop'])
    await page.keyboard.press('Escape')

    // A working one stops, asked first; then it can be tried again or dropped.
    await item('Long job').click({ button: 'right' })
    const working = await titles()
    expect(working.slice(0, -1)).toEqual(['Open thread', 'Rename', 'Open chat', 'New thread', 'Stop', 'Copy title'])
    // Where it works (its folder, or its worktree's branch) over Copy path, in Copy folder path's place.
    expect(working.at(-1)).toMatch(/.+Copy path$/)
    await menu.getByRole('menuitem', { name: 'Stop', exact: true }).click()
    await page.getByRole('alertdialog').getByRole('button', { name: 'Stop', exact: true }).click()
    await expect(section.locator('[data-thread-row="Long job"]')).toHaveAttribute('data-work-status', 'stopped')
    await item('Long job').click({ button: 'right' })
    await expect(menu.getByRole('menuitem', { name: 'Try again' })).toBeVisible()
    await menu.getByRole('menuitem', { name: 'Drop' }).click()
    await expect(item('Long job')).toHaveCount(0)

    // Open chat goes to the bot's chat on the Bots page.
    await item('Next job').click({ button: 'right' })
    await menu.getByRole('menuitem', { name: 'Open chat' }).click()
    await expect(page.locator('.roster-row.selected', { hasText: name })).toBeVisible()
  } finally {
    await restorePrefs()
    // Open chat may already have gone to Bots, whose entry pressed again would fold the list away.
    if (!(await page.locator('.nav-rail [data-page="bots"][aria-current="page"]').count())) await openPage(page, 'Bots').catch(() => {})
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('Settings holds Instructions and Agent first, Threads at once is Unlimited or a typed number, and the usage guard turns on', async () => {
  const { browser, page } = await attach()
  const name = `Threads at once e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name, 2)
    const details = await openDetails(page, 'Settings')
    await expect(details.locator('.card-section h3')).toHaveText(['Instructions', 'Agent', 'Profile', 'Workspace', /^Sandbox/, 'Limits', 'Activity', 'Connectors', 'Skills'])

    // Threads at once leads the Limits section: a typed number, or Unlimited (null), still there when Settings opens again.
    const limits = details.locator('.card-section', { has: page.locator('h3', { hasText: /^Limits$/ }) })
    const threadsInput = limits.getByRole('textbox', { name: 'At most' })
    await expect(threadsInput).toHaveValue('2')
    await threadsInput.fill('12')
    await threadsInput.press('Enter')
    await expect.poll(async () => (await botState(page, botId!)).maxThreads).toBe(12)
    await threadsInput.fill('0')
    await threadsInput.press('Enter')
    await expect(threadsInput).toHaveValue('12')
    // A click selects the number, so what's typed replaces it instead of landing beside it.
    await threadsInput.click()
    await page.keyboard.type('5')
    await threadsInput.press('Enter')
    await expect.poll(async () => (await botState(page, botId!)).maxThreads).toBe(5)
    await limits.getByRole('tab', { name: 'Unlimited' }).click()
    await expect.poll(async () => (await botState(page, botId!)).maxThreads).toBe(null)
    await openDetails(page, 'Details')
    const again = (await openDetails(page, 'Settings')).locator('.card-section', { has: page.locator('h3', { hasText: /^Limits$/ }) })
    await expect(again.getByRole('tab', { name: 'Unlimited' })).toHaveAttribute('aria-selected', 'true')
    await again.getByRole('tab', { name: 'Specific number' }).click()
    await expect.poll(async () => (await botState(page, botId!)).maxThreads).toBe(3)

    // The Limits section: every brake off unless turned on, each with the number it holds to once it's on.
    const usage = details.locator('.card-section', { has: page.locator('h3', { hasText: /^Limits$/ }) })
    const guard = usage.getByRole('switch').filter({ hasText: 'Slow down near usage limit' })
    const pause = usage.getByRole('switch').filter({ hasText: 'Pause bot-to-bot work near usage limit' })
    await expect(guard).toHaveAttribute('aria-checked', 'false')
    await expect(pause).toHaveAttribute('aria-checked', 'false')
    await expect(usage.getByRole('switch').filter({ hasText: 'Limit conversation rounds' })).toHaveAttribute('aria-checked', 'false')
    await expect(usage.locator('.value-row', { hasText: 'Starts at' })).toHaveCount(0)
    await expect.poll(async () => (await botState(page, botId!)).slowNearLimit).toBe(false)
    await guard.click()
    await expect.poll(async () => (await botState(page, botId!)).slowNearLimit).toBe(true)
    await guard.click()
    await expect.poll(async () => (await botState(page, botId!)).slowNearLimit).toBe(false)
    await pause.click()
    await expect.poll(async () => (await botState(page, botId!)).pauseNearLimit).toBe(true)
    const startsAt = usage.locator('.value-row', { hasText: 'Starts at' })
    await expect(startsAt.locator('.stepper-value')).toHaveText('90%')
    await startsAt.getByRole('button', { name: 'Decrease' }).click()
    await expect.poll(async () => (await botState(page, botId!)).pauseNearLimitPercent).toBe(85)
    await startsAt.getByRole('button', { name: 'Increase' }).click()
    await startsAt.getByRole('button', { name: 'Increase' }).click()
    await expect(startsAt.locator('.stepper-value')).toHaveText('95%')
    await expect(startsAt.getByRole('button', { name: 'Increase' })).toBeDisabled()

    // Work without you: Limit waiting tasks, off and at 20 until turned on, saved per key.
    await expect(usage.getByText('Work without you', { exact: true })).toBeVisible()
    expect((await botState(page, botId)).limits?.waitingTasks).toEqual({ on: false, at: 20 })
    const tasks = usage.getByRole('switch').filter({ hasText: 'Limit waiting tasks' })
    await expect(tasks).toHaveAttribute('aria-checked', 'false')
    await tasks.click()
    await expect.poll(async () => (await botState(page, botId!)).limits?.waitingTasks).toEqual({ on: true, at: 20 })
    const atMost = usage.locator('.value-row', { hasText: 'At most' }).filter({ has: page.locator('.stepper-value') })
    await expect(atMost).toHaveCount(1)
    await atMost.getByRole('button', { name: 'Increase' }).click()
    await expect(atMost.locator('.stepper-value')).toHaveText('25')
    await expect.poll(async () => (await botState(page, botId!)).limits?.waitingTasks).toEqual({ on: true, at: 25 })
    expect((await botState(page, botId)).limits?.waitingRequests).toEqual({ on: false, at: 16 })
    expect((await botState(page, botId)).limits?.conversationRounds).toEqual({ on: false, at: 8 })
    await usage.getByRole('switch').filter({ hasText: 'Limit conversation rounds' }).click()
    await expect.poll(async () => (await botState(page, botId!)).limits?.conversationRounds).toEqual({ on: true, at: 8 })
    await shoot(usage, 'test-results/limits-section.png')
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a bot can drop the agent's MCP servers and restore them", async () => {
  const { browser, page } = await attach()
  const id = await openBot(page, `MCP e2e ${Date.now()}`, 1, 'claude')
  try {
    const toggle = (await openDetails(page, 'Settings')).getByRole('switch').filter({ hasText: "Use the agent's MCP servers" })
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await toggle.click()
    await expect.poll(async () => (await botState(page, id)).harnessMcp).toBe(false)
    await expect(toggle).toContainText('Claude Code skips account connectors')
    await shoot(toggle, 'test-results/agent-mcp.png')
    await api(page, 'updateBot', { id, backend: 'codex' })
    await expect(toggle).toContainText('Codex disables entire plugins')
    await toggle.click()
    await expect.poll(async () => (await botState(page, id)).harnessMcp).toBe(true)
    await expect(toggle).not.toContainText('Codex disables entire plugins')
  } finally {
    await cleanUp(page, id)
    await browser.close()
  }
})

test("the agent's own session messaging is a closed switch, last in Work without you, only for an agent Codync can close it for", async () => {
  const { browser, page } = await attach()
  const name = `Claude messaging e2e ${Date.now()}`
  const other = `Custom messaging e2e ${Date.now()}`
  const ids: string[] = []
  try {
    // An agent without a channel Codync can close (here the custom one, like Codex) has no switch and no value.
    ids.push(await openBot(page, other, 1))
    expect((await botState(page, ids[0])).agentMessaging).toBe(null)
    const plain = (await openDetails(page, 'Settings')).locator('.card-section', { has: page.locator('h3', { hasText: /^Limits$/ }) })
    await expect(plain.getByText('Work without you', { exact: true })).toBeVisible()
    await expect(plain.getByRole('switch').filter({ hasText: "Allow the agent's own session messaging" })).toHaveCount(0)

    ids.push(await openBot(page, name, 1, 'claude'))
    expect((await botState(page, ids[1])).agentMessaging).toBe(false)
    const limits = (await openDetails(page, 'Settings')).locator('.card-section', { has: page.locator('h3', { hasText: /^Limits$/ }) })
    const allow = limits.getByRole('switch').filter({ hasText: "Allow the agent's own session messaging" })
    await expect(allow).toHaveAttribute('aria-checked', 'false')
    await expect(limits.getByRole('switch').last()).toHaveText(/Allow the agent's own session messaging/)
    await allow.click()
    await expect.poll(async () => (await botState(page, ids[1])).agentMessaging).toBe(true)
    await expect(allow).toHaveAttribute('aria-checked', 'true')
    await shoot(limits, 'test-results/limits-agent-messaging.png')
    await allow.click()
    await expect.poll(async () => (await botState(page, ids[1])).agentMessaging).toBe(false)
  } finally {
    for (const id of ids) await cleanUp(page, id)
    await browser.close()
  }
})

test("a group's Limits section stops its room turns at the rounds the user picks", async () => {
  const { browser, page } = await attach()
  const name = `Group limits e2e ${Date.now()}`
  const groupName = `Limits group e2e ${Date.now()}`
  let botId: string | undefined
  let groupId: string | undefined
  try {
    botId = await openBot(page, name, 1)
    groupId = (await api<{ bot: { id: string } }>(page, 'createBot', { name: groupName, kind: 'group', members: [botId] })).bot.id
    const group = async () => (await api<{ bot: BotState }>(page, 'updateBot', { id: groupId })).bot
    await page.locator('.roster-row', { hasText: groupName }).click()
    // A group's details panel is its members, with no tabs; Add Member opens the group's editor.
    const details = page.locator('.details-panel')
    if (!(await details.isVisible())) await page.locator('.title-pill').click()
    await details.locator('.details-members .member-row', { hasText: 'Add Member' }).click()
    const limits = page.locator('.card-section', { has: page.locator('h3', { hasText: /^Limits$/ }) })
    const rounds = limits.getByRole('switch').filter({ hasText: 'Limit rounds' })
    await expect(rounds).toHaveAttribute('aria-checked', 'false')
    await expect(limits.getByRole('switch').filter({ hasText: 'Limit replies' })).toHaveAttribute('aria-checked', 'false')
    await rounds.click()
    const atMost = limits.locator('.value-row', { hasText: 'At most' })
    await expect(atMost.locator('.stepper-value')).toHaveText('3')
    await atMost.getByRole('button', { name: 'Increase' }).click()
    await page.getByRole('button', { name: 'Save' }).click()
    await expect.poll(async () => (await group()).limits?.groupRounds).toEqual({ on: true, at: 4 })
    expect((await group()).limits?.groupReplies).toEqual({ on: false, at: 10 })
  } finally {
    if (groupId) await api(page, 'deleteBot', { botId: groupId }).catch(() => {})
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('near the usage limit a task waits saying why, starts anyway, and the gear opens the setting that lets it run', async () => {
  const { browser, page } = await attach()
  const name = `Usage guard e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // A bot on Claude Code (the scripted agent standing in) that slows down near the limit, at 91% of its five-hour window.
    botId = await openBot(page, name, 3, 'claude')
    await api(page, 'updateBot', { id: botId, slowNearLimit: true })
    await claudeStatusline(91)
    await addWork(page, botId, 'First job', HOLD)
    await expect.poll(async () => (await statuses(page, botId!))['First job']).toBe('working')
    await addWork(page, botId, 'Second job', HOLD)
    const details = await openDetailsFromCapsule(page)
    const second = row(details, 'Event box', 'Second job')
    await expect(second).toContainText('Waiting: Claude Code usage near limit')
    // The reason has its own line under the title and reads whole; the title stays whole beside the hidden actions.
    expect(await second.locator('.work-row-name .truncate').first().evaluate(isCut)).toBe(false)
    expect(await second.locator('.work-row-reason').evaluate((el) => el.scrollWidth > el.clientWidth)).toBe(false)

    // Start anyway: it runs beside the first, which gives nothing up.
    await hoverAction(second, 'Start anyway')
    await expect.poll(async () => statuses(page, botId!)).toEqual({ 'First job': 'working', 'Second job': 'working' })

    // The next one waits too; its gear lands on the switch, and turning it off starts it.
    await addWork(page, botId, 'Third job', HOLD)
    await hoverAction(row(details, 'Event box', 'Third job'), 'Slow down near usage limit')
    const guard = details.getByRole('switch').filter({ hasText: 'Slow down near usage limit' })
    await expect(guard).toHaveAttribute('aria-checked', 'true')
    await guard.click()
    // It starts: no longer waiting. Saving Settings put the bot on Claude Code itself (only a custom agent keeps a
    // command), which the sandbox may not have, so how its thread goes on is no part of this.
    await expect.poll(async () => (await statuses(page, botId!))['Third job']).not.toBe('waiting')
  } finally {
    await claudeStatusline(5)
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('a thread waiting on the user keeps its seat: the next task waits, and starts once the first is done', async () => {
  const { browser, page } = await attach()
  const name = `Work seat e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name, 1)
    // The first thread asks for approval once `release-seat` is in the bot's folder; the second waits for its seat.
    await addWork(page, botId, 'Asks first', 'PERMISSION:seat')
    await addWork(page, botId, 'Goes next', HOLD)
    expect(await statuses(page, botId)).toEqual({ 'Asks first': 'working', 'Goes next': 'waiting' })

    // Its card raised, the first thread keeps its seat: answering it never makes two of one.
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-seat'), '')
    const card = page.locator('.permission-card', { hasText: 'Work · Asks first' })
    await expect(card).toBeVisible()
    const details = await openDetailsFromCapsule(page)
    await expect(row(details, 'Threads', 'Asks first')).toHaveAttribute('data-work-status', 'needsYou')
    await expect(section(details, 'Threads').locator('.work-section-count')).toHaveText('1 / 1')
    await expect(section(details, 'Threads').locator('.work-row.free')).toHaveCount(0)
    await expect(row(details, 'Event box', 'Goes next')).toHaveAttribute('data-work-status', 'waiting')
    expect((await statuses(page, botId))['Goes next']).toBe('waiting')

    // Answered, it reports, and the next takes its seat.
    await card.getByRole('button', { name: 'Allow', exact: true }).click()
    await expect(page.locator('.transcript')).toContainText('Report Asks first')
    await expect(row(details, 'Recent', 'Asks first')).toHaveAttribute('data-work-status', 'done')
    await expect(row(details, 'Threads', 'Goes next')).toHaveAttribute('data-work-status', 'working')
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('the bot passes words on to a working task: its thread shows them as told, and it reports once after them', async () => {
  const { browser, page } = await attach()
  const name = `Work tell e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Audit the repo', 'HOLD:tell')

    // The chat's update_task: the thread takes the words in the work it is in, before it reports. Its agent takes
    // nothing into a running turn, so that turn gives way to one on the words, which works until released.
    await api(page, 'send', { botId, text: 'UPDATE Audit the repo|AWAIT:tell and the tests' })
    await expect(page.locator('.transcript')).toContainText('Updated:')
    await expect(page.locator('.transcript')).toContainText('reads this at its next step')

    // In its thread they read as what it was told, not as the user's message waiting with Send now.
    const details = await openDetailsFromCapsule(page)
    const thread = await openThread(details, row(details, 'Threads', 'Audit the repo'))
    await expect(thread.locator('.conversation-capsule')).toHaveText([name, name])
    await expectCenteredRecords(thread.locator('.conversation-capsule'))
    await shoot(thread.locator('.transcript-content'), test.info().outputPath('consecutive-records.png'))
    await expect(thread.locator('.work-thread-quote', { hasText: 'and the tests' })).toHaveCount(0)
    await expect(thread.locator('.work-thread-mine', { hasText: 'and the tests' })).toHaveCount(0)
    await closeThread(details)

    // The task reports once: after them.
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-tell'), '')
    await expect(row(details, 'Recent', 'Audit the repo')).toHaveAttribute('data-work-status', 'done')
    await expect(page.locator('.transcript')).toContainText('Relayed: Heard AWAIT:tell and the tests')
    await expect(page.locator('.transcript .message.agent', { hasText: 'Relayed:' })).toHaveCount(1)

    // A question uses the fork. Only new words for the work have the thread itself go on.
    await api(page, 'send', { botId, text: 'TELL Audit the repo|status please' })
    await expect(page.locator('.transcript .message.agent', { hasText: 'Fork answered once' })).toHaveCount(1)
    await expect(row(details, 'Recent', 'Audit the repo')).toHaveAttribute('data-work-status', 'done')
    await api(page, 'send', { botId, text: 'UPDATE Audit the repo|check once more' })
    await expect(page.locator('.transcript')).toContainText('Relayed: Heard check once more')
    await expect(page.locator('.transcript .message.agent', { hasText: 'Fork answered once' })).toHaveCount(1)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('a thread that ends its turn while its background work runs waits in the background, then reports once', async () => {
  test.skip(process.platform === 'win32', NO_BACKGROUND_SESSIONS)
  const { browser, page } = await attach()
  const name = `Work background e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Review the PR', 'DETACH:held')

    // Its turn ended with a progress line, but the command it left runs: the task is still working, in the background.
    const details = await openDetailsFromCapsule(page)
    await expect(row(details, 'Threads', 'Review the PR')).toContainText('In the background')
    await expect.poll(async () => (await statuses(page, botId!))['Review the PR']).toBe('working')
    await expect(page.locator('.transcript .message.agent', { hasText: 'Relayed:' })).toHaveCount(0)
    const thread = await openThread(details, row(details, 'Threads', 'Review the PR'))
    await expect(thread.locator('.work-thread-quote', { hasText: 'What you left running has ended' })).toHaveCount(0)
    await closeThread(details)

    // Once the command is done, the thread reports once: its real report.
    // The host looks at detached work every 15 s, then asks the thread for its report.
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-held'), '')
    await expect(row(details, 'Recent', 'Review the PR')).toHaveAttribute('data-work-status', 'done', { timeout: 30_000 })
    // Its report keeps the progress line first, then what it said once asked.
    await expect(page.locator('.transcript')).toContainText('waiting for it to finishReport Review the PR: it finished, all green')
    await expect(page.locator('.transcript .message.agent', { hasText: 'Relayed:' })).toHaveCount(1)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('a thread that ends without a report is asked for it, and its task fails when none comes', async () => {
  const { browser, page } = await attach()
  const name = `Work no report e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Quiet', 'SILENT MUTE')
    // Not from the capsule: it goes as soon as the task fails, which on a slow machine is before it can be pressed.
    const details = await openDetails(page, 'Details')
    await expect(row(details, 'Recent', 'Quiet')).toHaveAttribute('data-work-status', 'failed')
    await expect(row(details, 'Recent', 'Quiet')).toContainText('it ended without a report')
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('a thread that only points back once its background work ended reports with its progress line first', async () => {
  test.skip(process.platform === 'win32', NO_BACKGROUND_SESSIONS)
  const { browser, page } = await attach()
  const name = `Work points back e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Watch the CI', 'DETACH:again AGAIN')

    // While its command runs it waits in the background and is not stopped.
    const details = await openDetails(page, 'Details')
    await expect(row(details, 'Threads', 'Watch the CI')).toContainText('In the background')
    // Once it ends, asked for its report, the thread only says it still waits: the report keeps its progress line first.
    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-again'), '')
    await expect(row(details, 'Recent', 'Watch the CI')).toHaveAttribute('data-work-status', 'done', { timeout: 30_000 })
    await expect(page.locator('.transcript').first()).toContainText('Still waiting for it')
  } finally {
    if (botId) writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-again'), '')
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a thread whose agent runs a workflow in the background shows it over its message box until it ends", async () => {
  const { browser, page } = await attach()
  const name = `Work background e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    // Like Claude's adapter, it reports its background work to a thread (`asyncTasks`).
    await api(page, 'updateBot', { id: botId, command: `${fixtureCommand(workAgent)} tasks` })
    await addWork(page, botId, 'Review the PR', 'WORKFLOW:capsule')

    const details = await openDetailsFromCapsule(page)
    const thread = await openThread(details, row(details, 'Threads', 'Review the PR'))
    const background = thread.locator('[data-background-capsule]')
    await expect(background).toContainText('code-change · Review: diff')
    await expect.poll(async () => (await statuses(page, botId!))['Review the PR']).toBe('working')

    writeFileSync(join(sandbox().home, 'bots', botId, 'workspace', 'release-capsule'), '')
    await expect(background).toHaveCount(0)
    await expect.poll(async () => (await statuses(page, botId!))['Review the PR']).toBe('done')
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('the bot looks back at a finished task: its status, result and thread steps', async () => {
  const { browser, page } = await attach()
  const name = `Work recall e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await openBot(page, name)
    await addWork(page, botId, 'Quick look', 'nothing to wait for')
    await expect.poll(async () => (await statuses(page, botId!))['Quick look']).toBe('done')

    // The fixture's recall_task: by words for the task, then by its id for the whole of it.
    await typeMessage(page, 'RECALL Quick look')
    const recalled = page.locator('.transcript .message.agent', { hasText: 'Recalled' })
    await expect(recalled).toContainText('Recalled Quick look: done | Report Quick look:')
    await expect(recalled).toContainText(/\| [1-9]\d* steps/)
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a thread the user starts runs at once past the bot's ceiling, stays out of its work_status, and is theirs to write to and stop", async () => {
  const { browser, page } = await attach()
  const name = `Work user thread e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // The bot's one seat is taken by its own task.
    botId = await openBot(page, name, 1)
    await addWork(page, botId, 'Busy job', HOLD)

    // A thread started from the Threads page doesn't wait for that seat: it works at once.
    await openPage(page, 'Threads')
    await page.locator('aside.sidebar .sidebar-header-action[aria-label="New thread"]').click()
    const start = page.locator('.new-thread')
    const chooser = start.locator('.thread-option[title="Choose a bot"]')
    if (await chooser.isEnabled()) {
      await chooser.click()
      await page.getByRole('menuitemradio', { name, exact: true }).click()
    }
    await expect(start).toContainText(`New thread with ${name}`)
    await start.getByRole('textbox').fill(`Mine ${HOLD}`)
    await start.getByRole('textbox').press('Enter')
    await expect.poll(() => statuses(page, botId!)).toEqual({ 'Busy job': 'working', [`Mine ${HOLD}`]: 'working' })

    // The user still writes to it and stops it, from its page.
    const thread = page.locator('main')
    const box = thread.getByRole('textbox', { name: 'Message this thread' })
    await box.fill('also check the tests')
    await box.press('Enter')
    await expect(thread.locator('.work-thread-mine', { hasText: 'also check the tests' })).toBeVisible()

    // The bot's own work_status lists its task, not the user's thread.
    await api(page, 'send', { botId, text: 'STATUS' })
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.locator('.transcript:not(.thread-chat .transcript)')
    await expect(chat).toContainText('Status:')
    const said = (await chat.locator('.chat-row', { hasText: 'Status:' }).last().innerText())
    expect(said).toContain('Busy job')
    expect(said).not.toContain('Mine')

    await openPage(page, 'Threads')
    await page.locator('aside.sidebar .thread-row', { hasText: `Mine ${HOLD}` }).first().click()
    await box.fill('')
    await thread.getByRole('button', { name: 'Stop', exact: true }).click()
    const ask = page.getByRole('alertdialog')
    if (await ask.isVisible().catch(() => false)) await ask.getByRole('button', { name: 'Stop' }).click()
    await expect.poll(async () => (await statuses(page, botId!))[`Mine ${HOLD}`]).toBe('stopped')
    expect((await statuses(page, botId!))['Busy job']).toBe('working')
  } finally {
    await cleanUp(page, botId)
    await browser.close()
  }
})

test("a bot replying in a group lists that reply outside the limit, and its row opens the group's chat", async () => {
  const { browser, page } = await attach()
  const name = `Work reply e2e ${Date.now()}`
  const groupName = `Reply group e2e ${Date.now()}`
  let botId: string | undefined
  let groupId: string | undefined
  const release = () => writeFileSync(join(sandbox().home, 'bots', botId!, 'workspace', 'release-e2e'), '')
  try {
    botId = await openBot(page, name, 1)
    groupId = (await api<{ bot: { id: string } }>(page, 'createBot', { name: groupName, kind: 'group', members: [botId] })).bot.id
    // The member's reply holds on `PAUSE:e2e` until released, so its group chat is at work meanwhile.
    await api(page, 'send', { botId: groupId, text: 'PAUSE:e2e hello' })
    await expect.poll(async () => ((await api<{ bot: { groupChats?: { group: string }[] } }>(page, 'updateBot', { id: botId })).bot.groupChats ?? []).map((r) => r.group), { timeout: 20_000 })
      .toEqual([groupId])

    const details = await openDetails(page, 'Details')
    // Under Threads, with the info button that says it takes no seat; the seats stay free.
    const reply = row(details, 'Threads', groupName)
    await expect(reply).toBeVisible()
    await expect(reply).toHaveAttribute('data-work-status', 'working')
    await expect(reply.getByRole('button', { name: 'Outside the thread limit' })).toBeVisible()
    await expect(section(details, 'Threads').locator('.work-section-count')).toHaveText('0 / 1')

    await reply.locator('.work-row-open').click()
    await expect(page.locator('.roster-row', { hasText: groupName })).toHaveAttribute('aria-current', /.+/)
    release()
    await expect.poll(async () => ((await api<{ bot: { groupChats?: unknown[] } }>(page, 'updateBot', { id: botId })).bot.groupChats ?? []).length, { timeout: 20_000 }).toBe(0)
  } finally {
    if (botId) { try { release() } catch { /* the folder may be gone */ } }
    if (groupId) await api(page, 'deleteBot', { botId: groupId }).catch(() => {})
    await cleanUp(page, botId)
    await browser.close()
  }
})

test('a bot with computer use and Manage the team takes routine runs as tasks in its box and a request in a conversation, and its chat stays free', async () => {
  const { browser, page } = await attach()
  const stamp = Date.now()
  let botId: string | undefined
  let senderId: string | undefined
  try {
    botId = await openBot(page, `Work boxed team e2e ${stamp}`, 3)
    const { bot } = await api<{ bot: { computer: boolean; manageTeam: boolean } }>(page, 'updateBot', { id: botId, computer: true, manageTeam: true })
    expect([bot.computer, bot.manageTeam]).toEqual([true, true])
    senderId = (await workBot(page, `Work boxed sender e2e ${stamp}`)).id

    // A routine's run is a thread of the box, not a turn of the chat.
    const { routine } = await api<{ routine: { id: string } }>(page, 'saveRoutine', { botId, name: 'Digest', instruction: HOLD, triggers: [{ type: 'webhook' }] })
    await api(page, 'runRoutine', { botId, id: routine.id })
    const details = await openDetails(page, 'Details')
    await expect(row(details, 'Threads', 'Digest')).toBeVisible({ timeout: 20_000 })

    // Another bot's request is answered in their conversation, which the chat only has a row for: no task, no turn.
    await api(page, 'send', { botId: senderId, text: `MESSAGE ${botId}|check the build ${HOLD}` })
    await expect.poll(async () => (await api<{ entries: { data: { conversation?: { state: string } } }[] }>(page, 'history', { botId, limit: 50 })).entries.find((e) => e.data.conversation)?.data.conversation?.state, { timeout: 20_000 }).toBe('waiting')
    expect((await botState(page, botId)).work.map((t) => t.title)).toEqual(['Digest'])

    // Both go on while the chat answers.
    await api(page, 'send', { botId, text: 'still there?' })
    await expect(page.locator('.message.agent', { hasText: 'reply: still there?' })).toBeVisible({ timeout: 20_000 })
  } finally {
    await cleanUp(page, botId)
    if (senderId) await api(page, 'deleteBot', { botId: senderId }).catch(() => {})
    await browser.close()
  }
})
