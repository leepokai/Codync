import { test, expect, type Page } from '@playwright/test'
import { resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { canRecall, canRecallStopped } from '../src/shared/recall.ts'
import { api, attach, shoot, steerBot, typeMessage } from './sandbox.ts'

type History = { entries: { kind: string; data: { text?: string; status?: string; removed?: boolean; attachments?: { id: string }[] } }[] }

/** Whether the turn answering `text` has started. */
async function started(page: Page, botId: string, text: string): Promise<boolean> {
  const { entries } = await api<History>(page, 'history', { botId })
  return entries.some((e) => e.kind === 'user' && e.data.text === text && e.data.status === 'sent')
}

test('a long queue scrolls, with its oldest message in reach', async () => {
  const { browser, page } = await attach()
  const name = `Long queue e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await steerBot(page, name, 120)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'first' })
    await expect.poll(() => started(page, bot.id, 'first')).toBe(true)
    for (let i = 1; i <= 40; i++) await api(page, 'send', { botId, text: `Waiting ${i}` })
    const queued = page.locator('.queued-row')
    await expect(queued).toHaveCount(40)

    await expect(page.locator('.composer .composer-input')).toBeInViewport()
    const list = page.locator('.queued-list')
    const count = page.locator('.queued-count')
    await expect(count).toHaveText('Queued · 40 ↓')
    await expect(list.getByRole('list')).toHaveAccessibleName('Queued · 40')
    const box = await list.boundingBox()
    expect(box!.y).toBeGreaterThan(0)
    expect(box!.height).toBeLessThan(260)
    const row = (text: string) => queued.filter({ hasText: new RegExp(`^${text}$`) })
    await expect(row('Waiting 1')).toBeInViewport()
    await expect(row('Waiting 40')).not.toBeInViewport()

    await shoot(page.locator('.queued-tray'), test.info().outputPath('queue-long.png'))
    await list.hover()
    await page.mouse.wheel(0, 2000)
    await expect(row('Waiting 40')).toBeInViewport()
    await expect(count).toHaveText('Queued · 40')
    await row('Waiting 40').getByRole('button', { name: 'Remove' }).click()
    await expect(queued).toHaveCount(39)
    await page.mouse.wheel(0, -2000)
    await expect(row('Waiting 1')).toBeInViewport()

    await expect(count).toHaveText('Queued · 39 ↓')
    // One typed here scrolls into view; the ones the computer got from elsewhere didn't.
    await typeMessage(page, 'typed here')
    await expect(row('typed here')).toBeInViewport()
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

test('a message sent while the bot works waits above the composer, then goes out now or is taken back', async () => {
  const { browser, page } = await attach()
  const name = `Queue e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await steerBot(page, name, 30)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const transcript = page.locator('.transcript')
    const queued = page.locator('.queued-row')

    await api(page, 'send', { botId, text: 'first' })
    await expect.poll(() => started(page, bot.id, 'first')).toBe(true)
    await typeMessage(page, 'second')
    await expect(queued.filter({ hasText: 'second' })).toBeVisible()
    await expect(page.locator('.queued-count')).toHaveCount(0)
    await expect(transcript).not.toContainText('second')
    await queued.filter({ hasText: 'second' }).getByRole('button', { name: 'Send now' }).click()
    // It joined the running turn: the chat shows it, and the reply took it in.
    await expect(queued).toHaveCount(0)
    await expect(transcript).toContainText('second')
    await expect(transcript).toContainText('Got: ')

    await api(page, 'send', { botId, text: 'third' })
    await expect.poll(() => started(page, bot.id, 'third')).toBe(true)
    await typeMessage(page, 'never sent')
    await queued.filter({ hasText: 'never sent' }).getByRole('button', { name: 'Remove' }).click()
    await expect(queued).toHaveCount(0)
    await expect(transcript).not.toContainText('never sent')
    // The row goes at once (`unqueue`), before the computer has taken the message back.
    await expect.poll(async () => (await api<History>(page, 'history', { botId })).entries.find((e) => e.data.text === 'never sent')).toBeUndefined()
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

test('a message that joined a turn its agent then drops without a word goes out again as the next turn', async () => {
  const { browser, page } = await attach()
  const name = `Queue drop e2e ${Date.now()}`
  let botId: string | undefined
  try {
    // Like Codex on a refused card: it takes the steered message in, then ends the turn as cancelled, saying nothing.
    const agent = resolve(__dirname, '../../../host/tests/fixtures/steer_agent.py')
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', {
      name, backend: 'custom', command: `${fixtureCommand(agent)} drops 30`, connectors: [], skills: [], notify: false,
    })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const queued = page.locator('.queued-row')

    await api(page, 'send', { botId, text: 'first' })
    await expect.poll(() => started(page, bot.id, 'first')).toBe(true)
    await typeMessage(page, 'second')
    await queued.filter({ hasText: 'second' }).getByRole('button', { name: 'Send now' }).click()
    // Not lost: the next turn answers it.
    await expect(page.locator('.transcript .message.agent', { hasText: 'Got: ' })).toContainText('second')
    await expect(queued).toHaveCount(0)
    const { entries } = await api<History>(page, 'history', { botId })
    expect(entries.filter((e) => e.kind === 'user' && e.data.text === 'second').map((e) => e.data.status)).toEqual(['sent'])
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

test('Edit brings a queued message back to the box with its file, before the draft; ↑ in an empty box brings the last', async () => {
  const { browser, page } = await attach()
  const name = `Queue edit e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { version } = await api<{ version: string }>(page, 'hello', {})
    test.skip(!canRecall(version), `the sandbox host (${version}) can't recall yet`)
    const bot = await steerBot(page, name, 60)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const queued = page.locator('.queued-row')
    const input = page.locator('.composer .composer-input')

    await api(page, 'send', { botId, text: 'first' })
    await expect.poll(() => started(page, bot.id, 'first')).toBe(true)
    const upload = crypto.randomUUID()
    await api(page, 'upload', { botId, uploadId: upload, name: 'notes.txt', offset: 0, data: 'aGk=', done: true })
    await api(page, 'send', { botId, text: 'update the README', attachments: [upload] })
    await api(page, 'send', { botId, text: 'run the tests' })
    await expect(queued).toHaveCount(2)

    await input.click()
    await page.keyboard.type('also this')
    await queued.filter({ hasText: 'update the README' }).getByRole('button', { name: 'Edit' }).click()
    await expect(queued).toHaveCount(1)
    await expect(input).toHaveText('update the README\n\nalso this')
    await expect(page.locator('.composer .file-chip', { hasText: 'notes.txt' })).toBeVisible()

    // Sent again: it waits at the end of the queue, with the same file.
    await input.click()
    await page.keyboard.press('Enter')
    await expect(queued).toHaveCount(2)
    await expect(queued.last()).toContainText('update the README')
    const { entries } = await api<History>(page, 'history', { botId })
    const again = entries.filter((e) => e.data.text?.startsWith('update the README') && !e.data.removed)
    expect(again.map((e) => e.data.attachments?.[0]?.id)).toEqual([upload])

    // ↑ in the empty box: the last one comes back; again, the one before it, in front.
    await input.click()
    await page.keyboard.press('ArrowUp')
    await expect(queued).toHaveCount(1)
    await expect(input).toHaveText('update the README\n\nalso this')
    await page.keyboard.press('ArrowUp')
    await expect(queued).toHaveCount(0)
    await expect(input).toHaveText('run the tests\n\nupdate the README\n\nalso this')
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

test('↑ right after a Stop brings the stopped message back with the one it dropped; not once the bot answered', async () => {
  const { browser, page } = await attach()
  const name = `Stop recall e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { version } = await api<{ version: string }>(page, 'hello', {})
    test.skip(!canRecallStopped(version), `the sandbox host (${version}) can't bring a stopped message back yet`)
    const bot = await steerBot(page, name, 15)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const transcript = page.locator('.transcript')
    const input = page.locator('.composer .composer-input')

    await typeMessage(page, 'rename the button')
    await expect.poll(() => started(page, bot.id, 'rename the button')).toBe(true)
    await typeMessage(page, 'and its label')
    await expect(page.locator('.queued-row')).toHaveCount(1)
    await page.locator('.composer').getByRole('button', { name: 'Stop', exact: true }).click()
    await expect.poll(async () => (await api<History>(page, 'history', { botId })).entries.at(-1)?.data.text).toBe('Stopped.')

    await input.click()
    await page.keyboard.press('ArrowUp')
    await expect(input).toHaveText('rename the button\n\nand its label')
    await expect(transcript).not.toContainText('rename the button')
    const { entries } = await api<History>(page, 'history', { botId })
    expect(entries.filter((e) => e.data.text === 'rename the button')).toEqual([])

    // Sent again and answered in full: ↑ no longer takes anything back.
    await page.keyboard.press('Enter')
    await expect(transcript.locator('.message.agent', { hasText: 'Done' })).toBeVisible({ timeout: 40_000 })
    await input.click()
    await page.keyboard.press('ArrowUp')
    await expect(input).toHaveText('')
    await expect(transcript).toContainText('rename the button')
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

test('a Stop right behind a message stops it, and one sent after the Stop is answered', async () => {
  const { browser, page } = await attach()
  const name = `Stop crossing e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await steerBot(page, name, 2)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const transcript = page.locator('.transcript')
    const answers = transcript.locator('.message.agent', { hasText: 'Done' })
    const userStatus = async (text: string) =>
      (await api<History>(page, 'history', { botId })).entries.find((e) => e.kind === 'user' && e.data.text === text)?.data.status

    // The Stop goes out the moment the computer has the message: mostly before its agent does.
    await typeMessage(page, 'stop this one')
    await expect.poll(() => userStatus('stop this one'), { intervals: [1] }).toBeDefined()
    await api(page, 'stop', { botId })
    await typeMessage(page, 'answer this one')

    // The first answer is to the second message: the stopped one, run to its end, would still hold that one in the queue.
    await expect(answers).toHaveCount(1)
    expect(await userStatus('answer this one')).toBe('sent')
    // Never handed to the agent, or its turn cut short.
    await expect(transcript).toContainText(/Not sent — stopped|Stopped\./)
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})
