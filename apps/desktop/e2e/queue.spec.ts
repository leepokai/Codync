import { test, expect, type Page } from '@playwright/test'
import { resolve } from 'node:path'
import { fixtureCommand } from './fixture-command.ts'
import { canRecall, canRecallStopped } from '../src/shared/recall.ts'
import { api, attach, echoBot, heldMessage, hostStore, steerBot, typeMessage } from './sandbox.ts'

type History = {
  entries: {
    id: string
    seq: number
    rev: number
    createdAt: number
    kind: string
    data: {
      text?: string
      status?: string
      notBefore?: number
      removed?: boolean
      pasted?: string[]
      attachments?: { id: string }[]
    }
  }[]
}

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
    const box = await list.boundingBox()
    expect(box!.y).toBeGreaterThan(0)
    expect(box!.height).toBeLessThan(260)
    const row = (text: string) => queued.filter({ hasText: new RegExp(`^${text}$`) })
    await expect(row('Waiting 1')).toBeInViewport()
    await expect(row('Waiting 40')).not.toBeInViewport()

    await list.hover()
    await page.mouse.wheel(0, 2000)
    await expect(row('Waiting 40')).toBeInViewport()
    await row('Waiting 40').getByRole('button', { name: 'Remove' }).click()
    await expect(queued).toHaveCount(39)
    await page.mouse.wheel(0, -2000)
    await expect(row('Waiting 1')).toBeInViewport()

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
    const { entries } = await api<History>(page, 'history', { botId })
    expect(entries.find((e) => e.data.text === 'never sent')).toBeUndefined()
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
      name,
      backend: 'custom',
      command: `${fixtureCommand(agent)} drops 30`,
      connectors: [],
      skills: [],
      notify: false,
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

test('schedule edits preserve lines and IME composition, reject stale clear-time, and cancel without returning', async () => {
  const { browser, page } = await attach()
  const name = `Schedule edit e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await echoBot(page, name)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const { row, id } = await heldMessage(page, botId, 'first\nsecond')
    const clock = row.getByRole('button', { name: 'Edit schedule', exact: true })
    await clock.click()
    const sheet = page.locator('.schedule-sheet')
    const prompt = sheet.locator('.schedule-text')
    await expect(prompt).toHaveValue('first\nsecond')
    await prompt.fill('edited\nin the sheet')
    await prompt.dispatchEvent('compositionstart')
    await prompt.dispatchEvent('keydown', { key: 'Enter', code: 'Enter', keyCode: 229, which: 229, isComposing: true, bubbles: true, cancelable: true })
    await expect(prompt).toHaveValue('edited\nin the sheet')
    await prompt.dispatchEvent('compositionend')
    await sheet.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(sheet).toBeHidden()
    await expect(clock).toBeFocused()
    await expect.poll(async () => {
      const { entries } = await api<History>(page, 'history', { botId })
      return entries.find((e) => e.id === id)?.data.text
    }).toBe('edited\nin the sheet')

    // A second window's save makes this sheet stale. Clear-time must not send its older words.
    await row.getByRole('button', { name: 'Edit schedule' }).click()
    await api(page, 'updateScheduled', { botId, entryId: id, text: 'newer from another window' })
    await sheet.getByRole('button', { name: 'Clear the time' }).click()
    await expect.poll(async () => {
      const { entries } = await api<History>(page, 'history', { botId })
      return [entries[0]?.data.text, entries[0]?.data.status]
    }).toEqual(['newer from another window', 'scheduled'])
    await expect(row).toHaveCount(1)
    const refusal = page.getByRole('alertdialog')
    await expect(refusal).toContainText('changed underneath you')
    // The refusal dialog takes focus, and Escape closes that dialog rather than the sheet under it.
    await expect(refusal.getByRole('button', { name: 'OK', exact: true })).toBeFocused()
    await page.keyboard.press('Escape')
    await expect(refusal).toBeHidden()
    await expect(sheet).toBeVisible()
    await expect.poll(() => page.evaluate(() => !!document.activeElement?.closest('.schedule-sheet'))).toBe(true)
    await sheet.getByRole('button', { name: 'Cancel', exact: true }).click()

    // A refused Save keeps the sheet, and the words in it: a stale revision is corrected, not thrown away.
    await row.getByRole('button', { name: 'Edit schedule' }).click()
    await sheet.locator('.schedule-text').fill('typed here, then refused')
    await api(page, 'updateScheduled', { botId, entryId: id, text: 'newer still, from the other window' })
    await sheet.getByRole('button', { name: 'Save', exact: true }).click()
    await expect(sheet).toBeVisible()
    await expect(sheet.locator('.schedule-text')).toHaveValue('typed here, then refused')
    await expect(refusal).toContainText('changed underneath you')
    await refusal.getByRole('button', { name: 'OK', exact: true }).click()
    // The newer words are what the message holds; the refused draft is still the user's to correct.
    await expect.poll(async () => {
      const { entries } = await api<History>(page, 'history', { botId })
      return entries[0]?.data.text
    }).toBe('newer still, from the other window')
    await sheet.getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(sheet).toBeHidden()

    await row.getByRole('button', { name: 'Remove', exact: true }).click()
    await expect(row).toHaveCount(0)
    const { entries } = await api<History>(page, 'history', { botId })
    expect(entries).toHaveLength(0)
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

test('editing a stacked schedule from its preview or pencil preserves the draft and saves to the selected row', async () => {
  const { browser, page } = await attach()
  const name = `Stacked schedules e2e ${Date.now()}`
  const day = `${new Date().getFullYear() + 1}-06-15`
  const originalTime = `${day}T10:00`
  const siblingTime = `${day}T09:00`
  const newTime = `${day}T08:00`
  const original = 'Review the plan\n\n' + 'Check every item. '.repeat(16) + '\nKeep the last paragraph.'
  const draft = 'Review the plan\n\nRevised second paragraph.'
  let botId: string | undefined
  try {
    const bot = await echoBot(page, name)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    for (const [text, time] of [['Leave this one alone', siblingTime], [original, originalTime]]) {
      await api(page, 'scheduleSend', { botId, text, notBefore: Date.parse(time), clientNonce: crypto.randomUUID() })
    }
    const rows = page.locator('.queued-row')
    const target = rows.filter({ hasText: 'Review the plan' })
    const pencil = target.getByRole('button', { name: 'Edit', exact: true })
    const sheet = page.getByRole('dialog', { name: 'Edit schedule', exact: true })
    const prompt = sheet.locator('.schedule-text')
    const picker = sheet.locator('input[type="datetime-local"]')
    const save = sheet.getByRole('button', { name: 'Save', exact: true })
    await expect(rows).toHaveCount(2)
    await expect(rows.last()).toContainText('Review the plan')
    await target.locator('.queued-preview').dblclick()
    await expect(prompt).toHaveValue(original)
    await expect(picker).toHaveValue(originalTime)
    await prompt.fill('discard these words')
    // Put only the renderer's clock 15 seconds before a different picker minute.
    const realNow = await page.evaluateHandle(() => Date.now)
    try {
      await page.evaluate((now) => { Date.now = () => now }, Date.parse(newTime) - 15_000)
      await picker.fill(newTime)
      await expect(save).toBeDisabled()
      await expect(sheet.getByText('Pick a time at least 30 seconds out')).toBeVisible()
    } finally {
      await realNow.evaluate((now) => { Date.now = now })
      await realNow.dispose()
    }
    await sheet.getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(pencil).toBeFocused()

    await page.keyboard.press('Enter')
    await expect(prompt).toHaveValue(original)
    await expect(picker).toHaveValue(originalTime)
    await prompt.fill(draft)
    await picker.fill(newTime)
    const opened = await api<History>(page, 'history', { botId })
    const entry = opened.entries.find((e) => e.data.text === original)!
    const sibling = opened.entries.find((e) => e.data.text === 'Leave this one alone')!
    // Make the opened revision stale for one Save, then let the host accept the same draft on retry.
    hostStore((db) => db.prepare('UPDATE entries SET rev = ? WHERE id = ?').run(entry.rev + 1, entry.id))
    await save.click()
    const refusal = page.getByRole('alertdialog')
    await expect(refusal).toContainText('changed underneath you')
    await refusal.getByRole('button', { name: 'OK', exact: true }).click()
    await expect(prompt).toHaveValue(draft)
    await expect(picker).toHaveValue(newTime)
    hostStore((db) => db.prepare('UPDATE entries SET rev = ? WHERE id = ?').run(entry.rev, entry.id))
    await save.click()
    await expect(sheet).toBeHidden()
    await expect(rows.first()).toContainText('Review the plan')
    await expect(pencil).toBeFocused()
    const { entries } = await api<History>(page, 'history', { botId })
    expect(entries.find((e) => e.id === entry.id)?.data).toMatchObject({ status: 'scheduled', text: draft, notBefore: Date.parse(newTime) })
    expect(entries.find((e) => e.id === sibling.id)).toEqual(sibling)
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

for (const timing of ['later', 'imminent'] as const) {
  test(`pencil and preview text edits keep the ${timing} schedule's exact fire time`, async () => {
    const { browser, page } = await attach()
    const name = `Schedule precision e2e ${Date.now()}`
    let botId: string | undefined
    try {
      const bot = await echoBot(page, name)
      botId = bot.id
      await page.locator('.roster-row', { hasText: name }).click()
      const fire = new Date(Date.now() + (timing === 'imminent' ? 40_000 : 300_000))
      fire.setSeconds(fire.getSeconds() || 1, 321)
      const notBefore = fire.getTime()
      const { entry } = await api<{ entry: { id: string } }>(page, 'scheduleSend', {
        botId, text: 'Original words', notBefore, clientNonce: crypto.randomUUID(),
      })
      const row = page.locator('.queued-row')
      const pencil = row.getByRole('button', { name: 'Edit', exact: true })
      const sheet = page.getByRole('dialog', { name: 'Edit schedule', exact: true })
      const save = sheet.getByRole('button', { name: 'Save', exact: true })
      await expect(row).toContainText('Original words')
      if (timing === 'imminent') {
        // Let the real host enter the last 30 seconds of a schedule it accepted through its API.
        await expect.poll(() => notBefore - Date.now(), { timeout: 20_000 }).toBeLessThan(28_000)
      }
      for (const opener of ['pencil', 'preview']) {
        if (opener === 'pencil') await pencil.click()
        else await row.locator('.queued-preview').dblclick()
        const text = `Edited from the ${opener}\nSecond paragraph.`
        await sheet.locator('.schedule-text').fill(text)
        await expect(save).toBeEnabled()
        if (timing === 'imminent') expect(notBefore - Date.now()).toBeGreaterThan(0)
        await save.click()
        await expect(sheet).toBeHidden()
        await expect(pencil).toBeFocused()
        const { entries } = await api<History>(page, 'history', { botId })
        expect(entries.find((e) => e.id === entry.id)?.data).toMatchObject({ status: 'scheduled', text, notBefore })
      }
    } finally {
      if (botId) {
        await api(page, 'stop', { botId }).catch(() => {})
        await api(page, 'deleteBot', { botId }).catch(() => {})
      }
      await browser.close()
    }
  })
}

test('a delivered schedule moves behind the chat written after it was scheduled', async () => {
  const { browser, page } = await attach()
  const name = `Schedule order e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await echoBot(page, name)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const { row } = await heldMessage(page, botId, 'scheduled first, delivered last')
    await api(page, 'send', { botId, text: 'written second, delivered second' })
    await expect(page.locator('.transcript')).toContainText('written second, delivered second')
    await row.getByRole('button', { name: 'Send now', exact: true }).click()
    await expect(row).toHaveCount(0)
    await expect(page.locator('.transcript .message.user').last()).toContainText('scheduled first, delivered last')

    const { entries } = await api<History>(page, 'history', { botId })
    const scheduled = entries.find((e) => e.data.text === 'scheduled first, delivered last')!
    const ordinary = entries.find((e) => e.data.text === 'written second, delivered second')!
    expect(scheduled.seq).toBeGreaterThan(ordinary.seq)
    expect(scheduled.createdAt).toBeGreaterThanOrEqual(ordinary.createdAt)
    expect(entries.filter((e) => e.kind === 'user').at(-1)?.id).toBe(scheduled.id)
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

test('the schedule clock opens a named sheet, keeps tab inside it, and returns focus as it closes', async () => {
  const { browser, page } = await attach()
  const name = `Schedule clock e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const bot = await echoBot(page, name)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const box = page.locator('.composer:not(.thread-chat .composer) .composer-input')
    await box.fill('hello later')
    const clock = page.locator('.composer-schedule')
    await clock.click()
    const sheet = page.locator('.schedule-sheet')
    const dialog = page.getByRole('dialog', { name: 'Schedule send…', exact: true })
    await expect(dialog).toBeVisible()
    await expect(sheet.locator('.schedule-time')).toBeFocused()
    for (let i = 0; i < 6; i++) {
      await page.keyboard.press('Tab')
      expect(
        await page.evaluate(() => {
          const open = document.querySelector('[role="dialog"]')
          return !!open && open.contains(document.activeElement)
        }),
      ).toBe(true)
    }
    await page.evaluate(() => {
      const mark = { saw: false }
      ;(window as unknown as { __scheduleEnding: { saw: boolean } }).__scheduleEnding = mark
      const obs = new MutationObserver((records) => {
        for (const record of records) {
          const target = record.target
          if (record.attributeName === 'data-ending-style' && target instanceof Element && target.classList.contains('modal-content')) mark.saw = true
        }
      })
      obs.observe(document.body, { attributes: true, subtree: true, attributeFilter: ['data-ending-style'] })
    })
    await sheet.getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(sheet).toBeHidden()
    await expect.poll(() => page.evaluate(() => (window as unknown as { __scheduleEnding?: { saw: boolean } }).__scheduleEnding?.saw === true)).toBe(true)
    await expect(clock).toBeFocused()

    await clock.click()
    await expect(dialog).toBeVisible()
    await sheet.locator('.schedule-time').fill('2027-06-15T09:30')
    await sheet.getByRole('button', { name: 'Schedule send', exact: true }).click()
    await expect(sheet).toBeHidden()
    await expect(box).toBeFocused()
    await expect.poll(async () => {
      const { entries } = await api<History>(page, 'history', { botId })
      return entries.some((e) => e.data.text === 'hello later' && e.data.status === 'scheduled')
    }).toBe(true)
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

test('a queued message recalled with a pasted block keeps the block when it is scheduled', async () => {
  const { browser, page } = await attach()
  const name = `Recall schedule e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { version } = await api<{ version: string }>(page, 'hello', {})
    test.skip(!canRecall(version), `the sandbox host (${version}) can't recall yet`)
    const bot = await steerBot(page, name, 60)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const queued = page.locator('.queued-row')
    await api(page, 'send', { botId, text: 'first' })
    await expect.poll(() => started(page, bot.id, 'first')).toBe(true)
    // The queued row carries a pasted mark, the way a paste in the box does.
    await api(page, 'send', { botId, text: 'recall me', pasted: ['recall me'] })
    const row = queued.filter({ hasText: 'recall me' })
    await expect(row).toHaveCount(1)

    // Edit recalls it: its words and its pasted block come back to the box together.
    await row.getByRole('button', { name: 'Edit' }).click()
    await expect(row).toHaveCount(0)
    const box = page.locator('.composer:not(.thread-chat .composer) .composer-input')
    await expect(box).toHaveText('recall me')

    // Cancel keeps the recalled block: a later schedule still carries it.
    const clock = page.locator('.composer-schedule')
    const sheet = page.locator('.schedule-sheet')
    await clock.click()
    await expect(page.getByRole('dialog', { name: 'Schedule send…', exact: true })).toBeVisible()
    await sheet.getByRole('button', { name: 'Cancel', exact: true }).click()
    await expect(sheet).toBeHidden()

    await clock.click()
    await expect(page.getByRole('dialog', { name: 'Schedule send…', exact: true })).toBeVisible()
    await sheet.locator('.schedule-time').fill('2027-06-15T09:30')
    await sheet.getByRole('button', { name: 'Schedule send', exact: true }).click()
    await expect(sheet).toBeHidden()

    // The held row keeps the pasted mark the recalled message brought.
    await expect.poll(async () => {
      const { entries } = await api<History>(page, 'history', { botId })
      const held = entries.find((e) => e.data.text === 'recall me' && e.data.status === 'scheduled' && !e.data.removed)
      return held?.data.pasted ?? []
    }).toContain('recall me')
  } finally {
    if (botId) {
      await api(page, 'stop', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await browser.close()
  }
})

test('↑ recalls the last live queued row, never a scheduled row shown after it', async () => {
  const { browser, page } = await attach()
  const name = `ArrowUp schedule e2e ${Date.now()}`
  let botId: string | undefined
  try {
    const { version } = await api<{ version: string }>(page, 'hello', {})
    test.skip(!canRecall(version), `the sandbox host (${version}) can't recall yet`)
    const bot = await steerBot(page, name, 60)
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()
    const queued = page.locator('.queued-row')
    const input = page.locator('.composer:not(.thread-chat .composer) .composer-input')
    await api(page, 'send', { botId, text: 'first' })
    await expect.poll(() => started(page, bot.id, 'first')).toBe(true)
    await api(page, 'send', { botId, text: 'queued tail' })
    await expect(queued.filter({ hasText: 'queued tail' })).toHaveCount(1)
    await api(page, 'scheduleSend', {
      botId,
      text: 'scheduled tail',
      notBefore: Date.now() + 60 * 60_000,
      clientNonce: crypto.randomUUID(),
    })
    const scheduled = queued.filter({ hasText: 'scheduled tail' })
    await expect(scheduled).toBeVisible()
    await expect(queued).toHaveCount(2)

    // The tray lists the scheduled row after the live one, but ↑ must take the live queued row.
    await input.click()
    await page.keyboard.press('ArrowUp')
    await expect(input).toHaveText('queued tail')
    await expect(queued).toHaveCount(1)
    await expect(scheduled).toBeVisible()

    // With only a scheduled row left, ↑ has nothing to recall and must not touch it.
    await input.fill('')
    await page.keyboard.press('ArrowUp')
    await expect(input).toHaveText('')
    await expect(scheduled).toBeVisible()
    await expect(queued).toHaveCount(1)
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
