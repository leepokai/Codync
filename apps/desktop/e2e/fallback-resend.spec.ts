import { test, expect, type Page } from '@playwright/test'
import { writeFileSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { addAccount, api, appPage, attach, dropLoginProfile, finishStandInSignIn, loginProfileRow, openDetails, openLoginProfiles, openPage, sandbox, signedInAccount, standInAgent } from './sandbox.ts'

// The scripted agent that fails with a usage limit while `<name>.limit` is in its folder (host/tests/fixtures/relay_agent.py).
const relayAgent = resolve(__dirname, '../../../host/tests/fixtures/relay_agent.py')

// A bot with no fallback whose agent is at its usage limit, with resend on; its id.
async function restedBot(page: Page, name: string): Promise<string> {
  await api(page, 'setAutoResend', { enabled: true })
  const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
    name, backend: 'custom', command: `${fixtureCommand(relayAgent)} primary`, connectors: [], skills: [], notify: false,
  })
  writeFileSync(join(sandbox().home, 'bots', bot.id, 'workspace', 'primary.limit'), '')
  return bot.id
}

// A bot with no fallback hits its usage limit: the message waits for the reset ("Will resend at …"), which Cancel calls
// off (docs/features/agent-fallback.md, Every agent failed).
test('a message every agent rested for waits for the reset, and Cancel calls the resend off', async () => {
  const { browser, page } = await attach()
  const name = `Resend e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await restedBot(page, name)
    await api(page, 'send', { botId, text: 'Hello', clientNonce: `n-${Date.now()}` })

    await page.locator('.roster-row', { hasText: name }).click()
    const chat = page.getByRole('log', { name: 'Messages' })
    await expect(chat.getByText(/^Will resend at /)).toBeVisible({ timeout: 30_000 })
    await page.screenshot({ path: 'test-results/fallback-resend-notice.png' })
    await chat.getByRole('button', { name: 'Cancel' }).click()
    await expect(chat.getByText('Resend cancelled')).toBeVisible()
    await expect(chat.getByText(/^Will resend at /)).toHaveCount(0)
    await expect(chat.getByRole('button', { name: 'Cancel' })).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

// Learning that an agent out of usage is signed in sends nothing before its limit resets; signing in to a fallback that
// refused the turn as signed out sends it at once (docs/features/agent-fallback/resend-sign-in.md).
test('a waiting message goes out early for a sign-in it needed, not for a check that finds its agent signed in', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const run = Date.now()
  const bots: string[] = []
  const profiles: string[] = []
  const chat = page.getByRole('log', { name: 'Messages' })
  const waiting = chat.getByText(/^Will resend at /)
  const open = async (name: string) => {
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: name }).click()
  }
  // A bot whose first message, `text`, waits for a reset; its name and its waiting notice.
  const waits = async (kind: string, agent: object, text: string) => {
    const name = `Resend ${kind} e2e ${run}`
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, ...agent, connectors: [], skills: [], notify: false })
    bots.push(bot.id)
    writeFileSync(join(sandbox().home, 'bots', bot.id, 'workspace', 'primary.limit'), '')
    await api(page, 'send', { botId: bot.id, text, clientNonce: `n-${name}` })
    await open(name)
    await expect(waiting).toBeVisible({ timeout: 30_000 })
    return name
  }
  try {
    await api(page, 'setAutoResend', { enabled: true })
    const devin = await standInAgent(page, 'devin')
    const signedIn = await signedInAccount(page, devin, 'E2E limited', (id) => profiles.push(id))
    const signedOut = await addAccount(page, devin, (id) => profiles.push(id))

    const limited = await waits('limited', { backend: devin.id, loginProfile: signedIn }, '[limit] Hello')
    expect((await api<{ signedIn: boolean }>(page, 'agentAuth', { backend: devin.id, loginProfile: signedIn })).signedIn).toBe(true)
    await api(page, 'refreshBackends', {})

    const fallbacks = [{ backend: devin.id, loginProfile: signedOut }]
    const command = `${fixtureCommand(relayAgent)} primary ${run}`
    const refused = await waits('refused', { backend: 'custom', command, fallbacks }, '[needs sign-in] Hello')
    await openLoginProfiles(page, devin)
    await loginProfileRow(page, signedOut).getByRole('button', { name: 'Sign in' }).click()
    await finishStandInSignIn(page)
    await expect(loginProfileRow(page, signedOut)).toContainText('Signed in')
    await open(refused)
    await expect(chat.getByText(`Devin stand-in on ${signedOut}, signed in`)).toBeVisible({ timeout: 30_000 })
    await expect(waiting).toHaveCount(0)
    await page.screenshot({ path: 'test-results/fallback-resend-signed-in.png' })

    // Sent too, it would have failed again by now, with a second notice.
    await open(limited)
    await expect(waiting).toHaveCount(1)
    await expect(chat.getByText('Resent')).toHaveCount(0)
    await page.screenshot({ path: 'test-results/fallback-resend-still-waits.png' })
  } finally {
    for (const botId of bots) await api(page, 'deleteBot', { botId }).catch(() => {})
    for (const id of profiles) await dropLoginProfile(page, id).catch(() => {})
    await browser.close()
  }
})

// A thread whose every agent rests needs the user until the reset (`wait: limitReset`), with no card in the chat: its
// row on Details opens its thread, which holds the notice and its Cancel (docs/features/work.md, Fallbacks and sign-in).
test('a thread waiting for the reset needs you, and its row opens the thread with the notice', async () => {
  const { browser, page } = await attach()
  const name = `Resend thread e2e ${Date.now()}`
  let botId: string | undefined
  try {
    botId = await restedBot(page, name)
    await api(page, 'startThread', { botId, text: 'Tidy the docs' })
    type Work = { title: string; status: string; wait?: { kind: string } }
    await expect.poll(async () => {
      const { bot: now } = await api<{ bot: { work: Work[] } }>(page, 'updateBot', { id: botId })
      const task = now.work.find((t) => t.title === 'Tidy the docs')
      return `${task?.status} ${task?.wait?.kind}`
    }, { timeout: 30_000 }).toBe('needsYou limitReset')

    await page.locator('.roster-row', { hasText: name }).click()
    const details = await openDetails(page, 'Details')
    const asking = details.locator('.work-row[data-work-status="needsYou"]', { hasText: 'Tidy the docs' })
    await asking.locator('.work-row-open').click()
    const thread = details.locator('.thread-chat')
    await expect(thread.getByText(/^Will resend at /)).toBeVisible()
    await page.screenshot({ path: 'test-results/fallback-resend-thread.png' })
    await thread.getByRole('button', { name: 'Cancel' }).click()
    await expect(thread.getByText(/^Will resend at /)).toHaveCount(0)
  } finally {
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

// A provider error partway through a reply (#1592): the thread waits to send its message again with no clock, and the
// new turn's clock starts at 0 instead of counting the minute it waited.
test("a thread sent again after a provider's error counts the new turn, not the wait", async () => {
  test.setTimeout(150_000) // the overloaded agent rests for a minute
  const { browser, page } = await attach()
  const name = `Resend clock e2e ${Date.now()}`
  let botId: string | undefined
  try {
    await api(page, 'setAutoResend', { enabled: true })
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      // An agent of this run's own (its last argument): one that failed within the hour rests longer than a minute.
      name, backend: 'custom', command: `${fixtureCommand(relayAgent)} primary ${Date.now()}`, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    const workspace = join(sandbox().home, 'bots', botId, 'workspace')
    const failure = { code: -32603, message: 'Internal error: API Error: Server error mid-response', data: { errorKind: 'server_error' } }
    writeFileSync(join(workspace, 'primary.error_once.json'), JSON.stringify(failure))
    writeFileSync(join(workspace, 'primary.stuck'), '') // the turn after it goes on until it is stopped
    await api(page, 'startThread', { botId, text: 'Tidy the docs' })

    await page.locator('.roster-row', { hasText: name }).click()
    const details = await openDetails(page, 'Details')
    await details.locator('.work-row[data-work-status="needsYou"]', { hasText: 'Tidy the docs' }).locator('.work-row-open').click()
    const thread = details.locator('.thread-chat')
    await expect(thread.getByText(/^Will resend at /)).toBeVisible()
    const line = thread.locator('.working-status')
    await expect(line).toHaveText('Waiting to resend')
    await page.screenshot({ path: 'test-results/fallback-resend-clock-waiting.png' })

    await expect(line).toHaveText(/0:0\d$/, { timeout: 90_000 })
    // The chat's capsule says the same of it: the task itself is over a minute old by now.
    await expect(page.locator('.work-capsule')).toHaveText(/0:[0-5]\d$/)
    await page.screenshot({ path: 'test-results/fallback-resend-clock-again.png' })
  } finally {
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

// Settings → Computers: "Resend when the limit resets", the computer's own switch (`setAutoResend`, `hello.autoResend`).
test('Resend when the limit resets is a switch of the computer', async () => {
  const { browser, page } = await attach()
  const hello = async () => (await api<{ autoResend?: boolean }>(page, 'hello', {})).autoResend
  try {
    await api(page, 'setAutoResend', { enabled: true })
    await openPage(page, 'Computers')
    const toggle = appPage(page).getByRole('switch', { name: /Resend when the limit resets/ })
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'false')
    await expect.poll(hello).toBe(false)
    await toggle.click()
    await expect(toggle).toHaveAttribute('aria-checked', 'true')
    await expect.poll(hello).toBe(true)
  } finally {
    await api(page, 'setAutoResend', { enabled: true }).catch(() => {})
    await browser.close()
  }
})

// Adding a fallback offers the bot's own agent on its other logins first, labelled Suggested, with an ⓘ saying why
// (it picks up the same session, so nothing of the conversation is lost).
test("the fallback editor's + suggests the bot's own agent on its other logins first", async () => {
  const { browser, page } = await attach()
  const name = `Suggested login e2e ${Date.now()}`
  let botId: string | undefined
  let profile: string | undefined
  try {
    // The bot runs on Devin's default login; another, signed in, is the login + suggests.
    const devin = await standInAgent(page, 'devin')
    await signedInAccount(page, devin, 'E2E suggested', (made) => { profile = made })
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'devin', connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await openPage(page, 'Bots')
    await page.locator('.roster-row', { hasText: name }).click()
    const panel = await openDetails(page, 'Settings')

    await panel.getByRole('button', { name: 'Why another login?' }).click()
    const about = page.getByRole('alertdialog', { name: 'Why another login?' })
    await expect(about).toContainText('picks up the same session')
    await about.getByRole('button', { name: 'OK' }).click()

    // The bot's agent on its other login comes first, labelled Suggested, then the other agents.
    await panel.getByRole('button', { name: 'Add fallback' }).click()
    const items = page.getByRole('menuitem')
    await expect(items.first()).toContainText(`${devin.name} (E2E suggested)`)
    await expect(items.first()).toContainText('Suggested')
    await expect(items.nth(1)).not.toContainText('Suggested')
    await page.keyboard.press('Escape')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (profile) await dropLoginProfile(page, profile).catch(() => {})
    await browser.close()
  }
})
