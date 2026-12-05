import { test, expect } from '@playwright/test'
import { api, attach } from './sandbox.ts'

test('a / later in the text offers the skills, and a picked skill is one chip that sends as /<id>', async () => {
  const { browser, page } = await attach()
  // Digits only: the list matches any part of a name, and letters of a stamp could match a typed query.
  const run = String(Date.now())
  const name = `Chip Bot ${run}`
  const { skill } = await api<{ skill: { id: string; name: string } }>(page, 'installSkill', { name: `Chip Skill ${run}`, description: 'Opens pages in a browser', instructions: 'Say hi.' })
  let botId: string | undefined
  const field = page.locator('.composer .composer-input')
  const rows = page.getByRole('listbox', { name: 'Commands' }).getByRole('option')
  const chip = field.locator(`.skill-chip[data-skill="${skill.id}"]`)
  try {
    const { bot } = await api<{ bot: { id: string } }>(page, 'createBot', { name, backend: 'custom', command: 'unused', connectors: [], skills: [skill.id], permission: 'auto', fastModeSupport: 'offered' })
    botId = bot.id
    await page.locator('.roster-row', { hasText: name }).click()

    // Inside a word or a URL a slash is only a slash.
    await field.fill('and/')
    await expect(rows).toHaveCount(0)
    await field.fill('see https://a/')
    await expect(rows).toHaveCount(0)

    // After a space: only the skills, not Fast mode or Side question, and typing filters them.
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
    await page.locator('.composer').screenshot({ path: 'test-results/skill-chip-composer-empty.png' })

    // The sent bubble draws the same chip, and copies and finds as the text.
    const bubble = page.locator('.bubble.user').last()
    await expect(bubble.locator(`.skill-chip[data-skill="${skill.id}"]`)).toHaveText(skill.name)
    await expect(bubble).toContainText('please')
    await bubble.screenshot({ path: 'test-results/skill-chip-bubble.png' })

    // A leading chip, for the screenshot.
    await field.fill(`/${skill.id} merge these`)
    await expect(chip).toHaveCount(1)
    await page.locator('.composer').screenshot({ path: 'test-results/skill-chip-composer.png' })
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    await api(page, 'removeSkill', { id: skill.id }).catch(() => {})
    await browser.close()
  }
})
