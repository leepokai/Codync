import { test, expect, type Locator, type Page } from '@playwright/test'
import { existsSync, mkdirSync, mkdtempSync, readdirSync, realpathSync, rmSync } from 'node:fs'
import { join, resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { animationsDone, api, attach, openDetails, openPage, planUnavailable, rosterRow, sandbox, setPref, sidePanel, typeMessage } from './sandbox.ts'

// A bot's Sandbox section (docs/features/codync-sandbox.md): the Codync sandbox holds a bot that asks nothing to its
// own folders and the added ones, a removed folder is closed again at its next turn, a limited network asks about a
// domain that isn't listed, and outside apps' threads are
// isolated until the user says twice they shouldn't be. A plan thread, always held, reads a picture sent into it and no
// other thread's files; a held bot in a group reads the group's and no other group's. Where this computer can't hold a
// bot (Windows, a runner without a sandbox) the choice is shown off, with the reason.

const root = resolve(__dirname, '../../..')
// The scripted agent that writes what it is told to without asking (host/tests/fixtures/sandbox_agent.py).
const agent = join(root, 'host/tests/fixtures/sandbox_agent.py')
const shots = process.env.CODYNC_SHOTS

interface Sandbox {
  hold: string; inEffect: string; isolateApps: boolean; unavailable: { text: string } | null; folders: { path: string; kind: string }[]
  network: string; domains: string[]; localPorts: number[]; networkUnavailable: string | null
}

test.beforeAll(async () => {
  const { browser, page } = await attach()
  await setPref(page, 'appLanguage', 'en')
  await page.reload()
  await browser.close()
})

test.afterAll(async () => {
  const { browser, page } = await attach()
  await page.evaluate(() => localStorage.removeItem('appLanguage'))
  await page.reload()
  await browser.close()
})

/** The bot's Sandbox settings as the host has them. */
const saved = async (page: Page, botId: string) => (await api<{ bot: { sandbox: Sandbox } }>(page, 'botSandbox', { botId })).bot.sandbox

async function makeBot(page: Page, name: string) {
  return (await api<{ bot: { id: string; cwd: string; sandbox: Sandbox } }>(page, 'createBot', {
    name, backend: 'custom', command: fixtureCommand(agent), connectors: [], skills: [], notify: false,
  })).bot
}

/** Drops a small picture on `composer`. */
async function dropPicture(composer: Locator) {
  await composer.evaluate((box) => {
    const pixel = 'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='
    const data = new DataTransfer()
    data.items.add(new File([Uint8Array.from(atob(pixel), (c) => c.charCodeAt(0))], 'shot.png', { type: 'image/png' }))
    box.dispatchEvent(new DragEvent('drop', { dataTransfer: data, bubbles: true, cancelable: true }))
  })
  await expect(composer.locator('.file-chips').getByRole('button', { name: 'Remove shot.png' })).toBeVisible()
}

/** The path on the computer of the picture sent to the chat or thread `id`. */
function sentPicture(id: string) {
  const uploads = join(sandbox().home, 'bots', id, 'uploads')
  const picture = join(uploads, readdirSync(uploads)[0], 'shot.png')
  expect(existsSync(picture)).toBe(true)
  return picture
}

/** The open bot's Sandbox section, unfolded. */
async function section(page: Page) {
  const details = await openDetails(page, 'Settings')
  const choices = details.getByRole('radiogroup', { name: 'Sandbox' })
  if (!(await choices.isVisible())) await details.getByRole('button', { name: /^Sandbox/ }).click()
  await choices.scrollIntoViewIfNeeded()
  return { details, choices }
}

test('the Codync sandbox holds a bot to its folders, added and removed in its settings', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Sandbox e2e ${Date.now()}`
  // Outside the temporary folders, which a sandbox leaves writable.
  mkdirSync(join(root, 'build'), { recursive: true })
  const place = realpathSync(mkdtempSync(join(root, 'build/sandbox-e2e-')))
  const [added, outside] = ['added', 'outside'].map((n) => { const dir = join(place, n); mkdirSync(dir); return dir })
  let botId: string | undefined
  try {
    const bot = await makeBot(page, name)
    botId = bot.id
    expect(bot.sandbox).toMatchObject({ hold: 'off', inEffect: 'off', isolateApps: true })
    await rosterRow(page, name).click()
    const { details, choices } = await section(page)
    const codync = choices.getByRole('radio', { name: /Codync sandbox/ })
    await expect(choices.getByRole('radio', { name: /^Off/ })).toBeChecked()
    if (bot.sandbox.unavailable) {
      await expect(codync).toBeDisabled()
      await expect(choices).toContainText(bot.sandbox.unavailable.text)
      test.skip(true, `this computer can't hold a bot, and says so: ${bot.sandbox.unavailable.text}`)
    }

    await codync.click()
    await expect(codync).toBeChecked()
    await expect.poll(async () => (await saved(page, bot.id)).inEffect).toBe('codync')
    await expect(details.getByText('This bot is in the Codync sandbox, so they always are too.')).toBeVisible()

    await details.getByRole('button', { name: 'Add folder' }).click()
    await page.getByRole('button', { name: 'Browse other folders' }).click()
    await page.getByRole('button', { name: 'Enter folder path' }).click()
    await page.getByRole('textbox', { name: 'Folder path' }).fill(added)
    await page.getByRole('button', { name: 'Go to folder' }).click()
    await expect(page.locator('.workspace-footer')).toContainText(added)
    await page.getByRole('button', { name: 'Use this folder' }).click()
    await expect(page.locator('.workspace-footer')).toHaveCount(0)
    await expect(details.getByText(added, { exact: true })).toBeVisible()
    expect((await saved(page, bot.id)).folders).toContainEqual({ path: added, kind: 'added' })
    if (shots) await page.screenshot({ path: join(shots, 'desktop-sandbox-on.png') })

    const ask = async (file: string) => {
      const wrote = (dir: string) => `DO:write:${join(dir, file)}`
      await api(page, 'send', { botId: bot.id, text: `${wrote(added)} ${wrote(outside)}`, clientNonce: crypto.randomUUID() })
      return page.locator('.chat-row', { hasText: /pid \d+ did: / })
    }
    await expect((await ask('one.txt')).last()).toContainText('write=wrote; write=refused', { timeout: 30_000 })
    expect([added, outside].map((dir) => existsSync(join(dir, 'one.txt')))).toEqual([true, false])

    await details.getByRole('button', { name: 'Remove folder' }).click()
    await expect(details.getByText(added, { exact: true })).toHaveCount(0)
    const answers = await ask('two.txt')
    await expect(answers).toHaveCount(2, { timeout: 30_000 })
    await expect(answers.last()).toContainText('write=refused; write=refused')

    // Off again: the whole account, as a bot that never had it on.
    await choices.getByRole('radio', { name: /^Off/ }).click()
    await expect.poll(async () => (await saved(page, bot.id)).inEffect).toBe('off')
    const free = await ask('three.txt')
    await expect(free).toHaveCount(3, { timeout: 30_000 })
    await expect(free.last()).toContainText('write=wrote; write=wrote')
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(place, { recursive: true, force: true })
    await browser.close()
  }
})

test('a limited network lists domains and ports, and a card asks about any other domain', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const name = `Network e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await makeBot(page, name)
    botId = bot.id
    test.skip(!!bot.sandbox.unavailable, `this computer can't hold a bot: ${bot.sandbox.unavailable?.text}`)
    await rosterRow(page, name).click()
    const { details, choices } = await section(page)
    await expect(details.getByRole('tab', { name: 'Allowlist' })).toHaveCount(0)
    await choices.getByRole('radio', { name: /Codync sandbox/ }).click()
    if (bot.sandbox.networkUnavailable) {
      await expect(details.getByText(bot.sandbox.networkUnavailable)).toBeVisible()
      await expect(details.getByRole('tab', { name: 'Allowlist' })).toHaveCount(0)
      test.skip(true, `this computer can't limit the network, and says so: ${bot.sandbox.networkUnavailable}`)
    }
    await expect(details.getByText('It can connect anywhere.')).toBeVisible()
    await details.getByRole('tab', { name: 'Allowlist' }).click()
    await expect.poll(async () => (await saved(page, bot.id)).network).toBe('allowlist')

    const add = async (button: string, field: string, text: string) => {
      await details.getByRole('button', { name: button }).click()
      const dialog = page.getByRole('alertdialog').filter({ hasText: button })
      await animationsDone(dialog)
      await dialog.getByRole('textbox', { name: field }).fill(text)
      await dialog.getByRole('button', { name: 'Add', exact: true }).click()
    }
    await add('Add domain', 'Domains', 'https://Listed.invalid/a')
    await expect(details.getByText('listed.invalid', { exact: true })).toBeVisible()
    // One the host won't take says why, and comes back to be corrected.
    await add('Add domain', 'Domains', 'not a domain')
    await expect(page.getByText('“not a domain” isn\'t a domain').first()).toBeVisible()
    if (shots) await page.screenshot({ path: join(shots, 'desktop-sandbox-refused.png') })
    await page.getByRole('button', { name: 'OK', exact: true }).click()
    const field = page.getByRole('textbox', { name: 'Domains' })
    await expect(field).toHaveValue('not a domain')
    expect((await saved(page, bot.id)).domains).toEqual(['listed.invalid'])
    await page.getByRole('alertdialog').filter({ hasText: 'Add domain' }).getByRole('button', { name: 'Cancel' }).click()
    await add('Add port', 'Local ports', '11434')
    await expect(details.getByText('11434', { exact: true })).toBeVisible()
    expect(await saved(page, bot.id)).toMatchObject({ domains: ['listed.invalid'], localPorts: [11434] })
    if (shots) await page.screenshot({ path: join(shots, 'desktop-sandbox-network.png') })

    // `.invalid` names lead nowhere, so nothing leaves the computer: the proxy lets one through, or says it blocked it.
    const ask = (host: string) => api(page, 'send', { botId: bot.id, text: `DO:proxy:${host}`, clientNonce: crypto.randomUUID() })
    const answers = page.locator('.chat-row', { hasText: /pid \d+ did: / })
    const card = page.locator('.approval-card')
    await ask('asked.invalid')
    await expect(card.getByText(`${name} wants to connect to asked.invalid`)).toBeVisible({ timeout: 30_000 })
    await expect(card.getByText('Not on its allowlist')).toBeVisible()
    await expect(card.locator('.approval-answer')).toHaveText([/Allow once/, /Allow for this conversation/, /Always allow/, /Deny/])
    if (shots) await page.screenshot({ path: join(shots, 'desktop-sandbox-network-card.png') })
    await card.getByRole('button', { name: /Deny/ }).click()
    await expect(answers.last()).toContainText('proxy=blocked', { timeout: 30_000 })
    await expect(page.locator('.request-line', { hasText: 'Connect to asked.invalid' })).toContainText('Denied')

    await ask('asked.invalid')
    await card.getByRole('button', { name: /Always allow/ }).click({ timeout: 30_000 })
    await expect(answers).toHaveCount(2, { timeout: 30_000 })
    await expect(answers.last()).toContainText('proxy=let')
    await expect(details.getByText('asked.invalid', { exact: true })).toBeVisible()

    await details.getByRole('tab', { name: 'Model only' }).click()
    await expect.poll(async () => (await saved(page, bot.id)).network).toBe('modelOnly')
    await expect(details.getByText('asked.invalid', { exact: true })).toHaveCount(0)
    await ask('asked.invalid')
    await expect(answers).toHaveCount(3, { timeout: 30_000 })
    await expect(answers.last()).toContainText('proxy=blocked')
    await expect(card).toHaveCount(0)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("a thread outside the bot's folders says why it stopped, and its button opens the Sandbox settings", async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const name = `Sandbox thread e2e ${Date.now()}`
  mkdirSync(join(root, 'build'), { recursive: true })
  const outside = realpathSync(mkdtempSync(join(root, 'build/sandbox-e2e-')))
  let botId: string | undefined
  try {
    const bot = await makeBot(page, name)
    botId = bot.id
    test.skip(!!bot.sandbox.unavailable, "this computer can't hold a bot")
    await api(page, 'setBotSandbox', { botId, change: { hold: 'codync' } })
    await api(page, 'startThread', { botId, text: name, setup: { cwd: outside } })
    await openPage(page, 'Threads')
    await page.locator(`[data-thread-row="${name}"]`).click()
    const fix = page.getByRole('button', { name: 'Open Sandbox settings' })
    await expect(fix).toBeVisible({ timeout: 30_000 })
    await fix.click()
    await expect(sidePanel(page).getByRole('button', { name: /^Sandbox/ })).toBeVisible()
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    rmSync(outside, { recursive: true, force: true })
    await openPage(page, 'Bots')
    await browser.close()
  }
})

test("a plan thread reads the picture sent into it, and never another thread's", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const name = `Plan files e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await makeBot(page, name)
    botId = bot.id
    const unavailable = await planUnavailable(page, bot.id)
    test.skip(!!unavailable, `this computer can't hold a plan thread: ${unavailable?.text}`)
    await rosterRow(page, name).click()
    const plan = async (topic: string) => {
      const field = page.locator('.composer:not(.thread-chat .composer) .composer-input')
      await field.fill(`/plan ${topic}`)
      await field.press('Enter')
      await page.locator('.chat-plan-notice', { hasText: `Planning · ${topic}` }).click()
      await expect(thread).toContainText(topic)
    }
    const thread = page.locator('.thread-chat[data-work-thread]').filter({ visible: true })
    const say = async (text: string) => {
      const field = thread.locator('.composer-input')
      await field.fill(text)
      await field.press('Enter')
    }

    await plan('First plan')
    await dropPicture(thread.locator('.composer'))
    await say('DO:attached:read DO:attached:write')
    await expect(thread).toContainText('attached=read; attached=refused', { timeout: 30_000 })
    await expect(thread.locator('.work-thread-mine .attachment-image-button img')).toBeVisible()
    if (shots) await page.screenshot({ path: join(shots, 'desktop-plan-reads-picture.png') })

    // The first plan's picture, by its path on the computer, from the second plan.
    const { bot: { work } } = await api<{ bot: { work: { thread: string }[] } }>(page, 'updateBot', { id: bot.id })
    const picture = sentPicture(work[0].thread)
    await plan('Second plan')
    await say(`DO:read:${picture}`)
    await expect(thread).toContainText('did: read=refused', { timeout: 30_000 })
    if (shots) await page.screenshot({ path: join(shots, 'desktop-plan-other-thread-refused.png') })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("a held bot in a group reads the picture sent into it, and never another group's", async () => {
  test.setTimeout(90_000)
  const { browser, page } = await attach()
  const stamp = Date.now()
  const made: string[] = []
  try {
    const bot = await makeBot(page, `Group files e2e ${stamp}`)
    made.push(bot.id)
    test.skip(!!bot.sandbox.unavailable, `this computer can't hold a bot: ${bot.sandbox.unavailable?.text}`)
    await api(page, 'setBotSandbox', { botId: bot.id, change: { hold: 'codync' } })
    const chat = page.locator('main').first()
    const openGroup = async (name: string, members: string[]) => {
      const group = (await api<{ bot: { id: string } }>(page, 'createBot', { name, kind: 'group', members })).bot.id
      made.unshift(group)
      await rosterRow(page, name).click()
      return group
    }

    const first = await openGroup(`First room ${stamp}`, [bot.id])
    await dropPicture(chat.locator('.composer'))
    await typeMessage(page, 'DO:attached:read DO:attached:write')
    await expect(chat.locator('.message.agent')).toContainText('attached=read; attached=refused', { timeout: 30_000 })
    if (shots) await page.screenshot({ path: join(shots, 'desktop-group-reads-picture.png') })

    // Making a group of the same members again opens the first one.
    const guest = await makeBot(page, `Guest e2e ${stamp}`)
    made.push(guest.id)
    await openGroup(`Second room ${stamp}`, [bot.id, guest.id])
    await typeMessage(page, `DO:read:${sentPicture(first)}`)
    await expect(chat.locator('.message.agent')).toContainText('did: read=refused', { timeout: 30_000 })
    if (shots) await page.screenshot({ path: join(shots, 'desktop-group-other-refused.png') })
  } finally {
    for (const botId of made) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})

test("outside apps' threads stay isolated until the user confirms they shouldn't be", async () => {
  test.setTimeout(60_000)
  const { browser, page } = await attach()
  const name = `App threads e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await makeBot(page, name)
    botId = bot.id
    await rosterRow(page, name).click()
    const { details } = await section(page)
    const toggle = details.getByRole('switch', { name: /Run in a sandbox/ })
    await expect(toggle).toBeChecked()

    await toggle.click()
    const dialog = page.getByRole('alertdialog').filter({ hasText: "Run outside apps' threads without a sandbox?" })
    await animationsDone(dialog)
    await expect(dialog).toContainText("It can also read Codync's sign-in files")
    if (shots) await page.screenshot({ path: join(shots, 'desktop-sandbox-confirm.png') })
    await dialog.getByRole('button', { name: 'Cancel' }).click()
    await expect(toggle).toBeChecked()
    expect((await saved(page, bot.id)).isolateApps).toBe(true)

    await toggle.click()
    await dialog.getByRole('button', { name: "Don't isolate" }).click()
    await expect(toggle).not.toBeChecked()
    await expect(sidePanel(page).getByText('Not isolated')).toBeVisible()
    await expect.poll(async () => (await saved(page, bot.id)).isolateApps).toBe(false)
    if (shots) await page.screenshot({ path: join(shots, 'desktop-sandbox-not-isolated.png') })

    // Back on at once, with nothing to confirm.
    await toggle.click()
    await expect(toggle).toBeChecked()
    await expect.poll(async () => (await saved(page, bot.id)).isolateApps).toBe(true)
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await browser.close()
  }
})
