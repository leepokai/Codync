import { test, expect } from '@playwright/test'
import { readFileSync } from 'node:fs'
import { join } from 'node:path'
import { api, attach, expectPlanUnavailable, openDetails, planUnavailable, sandbox, workBot } from './sandbox.ts'

test('a / later in the text offers the skills, and a picked skill is one capsule that sends as /<id>', async () => {
  const { browser, page } = await attach()
  // Digits only: the list matches any part of a name, and letters of a stamp could match a typed query.
  const run = String(Date.now())
  const name = `Chip Bot ${run}`
  const { skill } = await api<{ skill: { id: string; name: string } }>(page, 'installSkill', { name: `Chip Skill ${run}`, description: 'Opens pages in a browser', instructions: 'Say hi.' })
  let botId: string | undefined
  const field = page.locator('.composer .composer-input')
  const rows = page.getByRole('listbox', { name: 'Commands' }).getByRole('option')
  const chip = field.locator(`.command-capsule[data-command="${skill.id}"]`)
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command: 'unused', connectors: [], skills: [skill.id], permission: 'auto', fastModeSupport: 'offered' })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()

    // The whole list: Codync's commands and the skill, no Fast mode (it lives in the run options).
    await field.fill('/')
    await expect(rows.first()).toBeVisible()
    await expect(rows.filter({ hasText: 'Fast mode' })).toHaveCount(0)

    // Inside a word or a URL a slash is only a slash.
    await field.fill('and/')
    await expect(rows).toHaveCount(0)
    await field.fill('see https://a/')
    await expect(rows).toHaveCount(0)

    // After a space: only the skills, not Side question or Plan, and typing filters them.
    await field.fill('Open the page with ')
    await field.pressSequentially('/')
    await expect(rows).toHaveCount(1)
    await expect(rows.nth(0)).toContainText('Opens pages in a browser')
    await field.pressSequentially(skill.id.slice(0, 4))
    await expect(rows).toHaveCount(1)

    // Return picks it: one chip with the skill's name and its description on hover, the draft still `/<id>`.
    await field.press('Enter')
    await expect(field).toHaveAttribute('data-value', `Open the page with /${skill.id} `)
    await expect(chip).toHaveText(skill.name)
    await expect(chip).toHaveAttribute('title', 'Opens pages in a browser')
    await expect(chip.locator('[data-symbol="book.pages"]')).toHaveCount(1)
    await expect(rows).toHaveCount(0)
    await field.pressSequentially('now')
    await expect(field).toHaveAttribute('data-value', `Open the page with /${skill.id} now`)

    // Undo takes back the word typed, then the pick; Redo brings both back, chip and all.
    await field.press('ControlOrMeta+z')
    await expect(field).toHaveAttribute('data-value', `Open the page with /${skill.id} `)
    await field.press('ControlOrMeta+z')
    await expect(field).toHaveAttribute('data-value', `Open the page with /${skill.id.slice(0, 4)}`)
    await expect(chip).toHaveCount(0)
    await field.press('ControlOrMeta+Shift+z')
    await field.press('ControlOrMeta+Shift+z')
    await expect(field).toHaveAttribute('data-value', `Open the page with /${skill.id} now`)
    await expect(chip).toHaveCount(1)

    // A paste with no text (an image where the box takes no files) changes nothing.
    await field.evaluate((el) => el.dispatchEvent(new ClipboardEvent('paste', { clipboardData: new DataTransfer(), bubbles: true, cancelable: true })))
    await expect(field).toHaveAttribute('data-value', `Open the page with /${skill.id} now`)

    // The caret steps over the chip as one character.
    for (let i = 0; i < 5; i++) await field.press('ArrowLeft')
    await field.pressSequentially('it ')
    await expect(field).toHaveAttribute('data-value', `Open the page with it /${skill.id} now`)
    await expect(chip).toHaveCount(1)

    // Backspace right after it takes the whole chip.
    await field.press('ArrowRight')
    await field.press('Backspace')
    await expect(chip).toHaveCount(0)
    await expect(field).toHaveAttribute('data-value', 'Open the page with it  now')

    // Shift-Return adds a line, and a / starting that line opens the list too.
    await field.fill('first')
    await field.press('Shift+Enter')
    await field.pressSequentially('/')
    await expect(field).toHaveAttribute('data-value', 'first\n/')
    await expect(rows).toHaveCount(1)

    // Escape hides the list.
    await field.fill('Look ')
    await field.pressSequentially('/')
    await expect(rows).toHaveCount(1)
    await field.press('Escape')
    await expect(rows).toHaveCount(0)

    // Typed or pasted out in full, it turns into a chip too, and the message goes out as written.
    await field.fill(`check /${skill.id} please`)
    await expect(chip).toHaveCount(1)
    await field.press('End')
    await field.press('Enter')
    await expect(field).toHaveAttribute('data-value', '')
    await expect.poll(async () => {
      const { entries } = await api<{ entries: { kind: string; data: { text?: string } }[] }>(page, 'history', { botId })
      return entries.filter((e) => e.kind === 'user').map((e) => e.data.text)
    }).toEqual([`check /${skill.id} please`])
    await page.locator('.composer').screenshot({ path: 'test-results/command-capsule-composer-empty.png' })

    // The sent bubble draws the same chip, and copies and finds as the text.
    const bubble = page.locator('.bubble.user').last()
    await expect(bubble.locator(`.command-capsule[data-command="${skill.id}"]`)).toHaveText(skill.name)
    await expect(bubble).toContainText('please')
    await bubble.screenshot({ path: 'test-results/command-capsule-bubble.png' })

    // A leading chip, for the screenshot.
    await field.fill(`/${skill.id} merge these`)
    await expect(chip).toHaveCount(1)
    await page.locator('.composer').screenshot({ path: 'test-results/command-capsule-composer.png' })

    // Codync's own command is a capsule too, with its own symbol, in the box and in the bubble it leaves.
    const plan = '.command-capsule[data-command="plan"][data-icon="list.bullet.clipboard"]'
    await field.fill('/pla')
    const unavailable = await planUnavailable(page, bot.id)
    if (unavailable) {
      // Without plan mode here the row says why instead of filling in; a `/plan` typed out is still its capsule.
      await expectPlanUnavailable(page, () => rows.filter({ hasText: 'Plan' }).first().click(), unavailable.text)
      await field.fill('/plan ')
      await expect(field.locator(plan)).toHaveText('Plan')
      return
    }
    await rows.filter({ hasText: 'Plan' }).first().click()
    await expect(field).toHaveAttribute('data-value', '/plan ')
    await expect(field.locator(plan)).toHaveText('Plan')
    await field.pressSequentially('the release with /' + skill.id)
    await expect(field.locator('.command-capsule')).toHaveCount(1, { timeout: 1000 })
    await page.locator('.composer').screenshot({ path: 'test-results/command-capsule-plan-composer.png' })
    await field.press('End')
    await field.press('Enter')
    const planned = page.locator('.bubble.user', { hasText: 'the release' }).last()
    await expect(planned.locator(plan)).toHaveCount(1)
    await planned.screenshot({ path: 'test-results/command-capsule-plan-bubble.png' })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await api(page, 'removeSkill', { id: skill.id }).catch(() => {})
    await browser.close()
  }
})

test('a skill sent in a thread is its capsule in the thread\'s bubble, and the thread\'s agent reads it', async () => {
  const { browser, page } = await attach()
  const run = String(Date.now())
  const name = `Thread Chip Bot ${run}`
  const { skill } = await api<{ skill: { id: string; name: string } }>(page, 'installSkill', { name: `Thread Skill ${run}`, description: 'Opens pages in a browser', instructions: 'Say hi.' })
  let botId: string | undefined
  try {
    botId = (await workBot(page, name)).id
    await api(page, 'updateBot', { id: botId, skills: [skill.id] })
    await page.locator('.roster-row', { hasText: name }).click()
    await api(page, 'send', { botId, text: 'ADD Quick look|nothing to wait for' })
    await expect.poll(async () => (await api<{ bot: { work: { title: string; status: string }[] } }>(page, 'updateBot', { id: botId })).bot.work
      .find((t) => t.title === 'Quick look')?.status, { timeout: 20_000 }).toBe('done')

    // Its thread, from Details: the task's row.
    const details = await openDetails(page, 'Details')
    await details.locator('.work-row[data-work-status]', { hasText: 'Quick look' }).locator('.work-row-open').click()
    const thread = details.locator('.thread-chat')
    const box = thread.getByRole('textbox', { name: 'Message this thread' })

    // The thread's box lists the skill, not the bot's own chat's commands, and picks it as a capsule.
    await box.fill('/')
    const rows = page.getByRole('listbox', { name: 'Commands' }).getByRole('option')
    await expect(rows.filter({ hasText: skill.name })).toHaveCount(1)
    await expect(rows.filter({ hasText: 'Side question' })).toHaveCount(0)
    await box.fill(`/${skill.id} look again`)
    await expect(box.locator(`.command-capsule[data-command="${skill.id}"]`)).toHaveCount(1)
    await box.press('Enter')

    // Sent, its bubble draws the skill as the chat's does: one capsule with the skill's name, then the words.
    const mine = thread.locator('.work-thread-mine', { hasText: 'look again' })
    const chip = mine.locator(`.command-capsule[data-command="${skill.id}"]`)
    await expect(chip).toHaveText(skill.name)
    await expect(chip.locator('[data-symbol="book.pages"]')).toHaveCount(1)
    await expect(mine.locator('[data-find-text]')).not.toContainText(`/${skill.id}`)
    await mine.screenshot({ path: 'test-results/thread-command-capsule.png' })

    // And the thread's agent was told to read the skill first, as in the chat.
    const prompts = () => readFileSync(join(sandbox().home, 'bots', botId!, 'workspace', 'prompts.jsonl'), 'utf8')
    await expect.poll(prompts, { timeout: 20_000 }).toContain(`The user picked the \\"${skill.name}\\" skill`)
  } finally {
    if (botId) {
      await api(page, 'stopWork', { botId }).catch(() => {})
      await api(page, 'deleteBot', { botId }).catch(() => {})
    }
    await api(page, 'removeSkill', { id: skill.id }).catch(() => {})
    await browser.close()
  }
})
