import { test, expect, type Locator } from '@playwright/test'
import { api, attach, echoBot, rosterRow, shoot } from './sandbox.ts'

const direction = (locator: Locator) => locator.evaluate((element) => getComputedStyle(element).direction)

/** The empty space on each side of the words of `locator`'s first line, inside its content box. */
const beside = (locator: Locator) => locator.evaluate((element) => {
  const range = document.createRange()
  range.selectNodeContents(element)
  const lines = [...range.getClientRects()].filter((r) => r.width > 0)
  const line = lines.filter((r) => Math.abs(r.top + r.height / 2 - lines[0]!.top - lines[0]!.height / 2) < r.height / 2)
  const box = element.getBoundingClientRect(), style = getComputedStyle(element)
  return {
    left: Math.min(...line.map((r) => r.left)) - box.left - parseFloat(style.paddingLeft),
    right: box.right - parseFloat(style.paddingRight) - Math.max(...line.map((r) => r.right)),
  }
})
const startsRight = async (locator: Locator) => {
  const { left, right } = await beside(locator)
  expect(right).toBeLessThan(5)
  expect(left).toBeGreaterThan(20)
}
const startsLeft = async (locator: Locator) => {
  const { left, right } = await beside(locator)
  expect(left).toBeLessThan(5)
  expect(right).toBeGreaterThan(20)
}
const x = async (locator: Locator) => (await locator.boundingBox())!.x

const reply = `مرحبا بك في Codync، هذه رسالة طويلة بما يكفي لتأخذ عرض الفقاعة كله وتنزل إلى سطر آخر حتى نرى كيف تبدأ السطور

- عنصر في القائمة
  - عنصر أعمق

> اقتباس قصير

| اسم | حجم |
|---|---|
| ملف | 12 |

In English

\`\`\`
npm test
\`\`\``

// #819: Arabic and Hebrew read from the right, block by block, while English and code around them read from the left.
test('a message in Arabic reads from the right, and its English and code from the left', async () => {
  test.setTimeout(120_000)
  const { browser, page } = await attach()
  const run = Date.now()
  const name = `Right to left e2e ${run}`
  let botId: string | undefined, skillId: string | undefined
  try {
    const { skill } = await api<{ skill: { id: string } }>(page, 'installSkill', { name: `Chip Skill ${run}`, description: 'Checks the chip', instructions: 'Say hi.' })
    skillId = skill.id
    botId = (await echoBot(page, name)).id
    await api(page, 'updateBot', { id: botId, skills: [skillId] })
    await rosterRow(page, name).click()
    // A bot writes in its chat once it has a session: its answer to a first message, which covers its agent's start too.
    await api(page, 'send', { botId, text: 'hello' })
    await expect(page.locator('.bubble.agent')).toHaveCount(1, { timeout: 45_000 })
    await api(page, 'chatCall', { botId, name: 'send_message', arguments: { to: 'user', text: reply } })
    const bubble = page.locator('.bubble.agent', { hasText: 'In English' })
    await expect(bubble).toHaveCount(1)

    const block = (words: string) => bubble.locator('.md-spaced', { hasText: words })
    await startsRight(block('اقتباس'))
    // The quote's bar is on that side too.
    expect(await block('اقتباس').evaluate((element) => getComputedStyle(element).boxShadow)).toContain(' -3px 0px')
    await startsLeft(block('In English'))
    expect(await direction(bubble.locator('.md-code-text'))).toBe('ltr')
    // A list's marker stands on the right of its words, a deeper one further in.
    for (const words of ['عنصر في', 'عنصر أعمق']) {
      await startsRight(block(words))
      expect(await x(block(words).locator('.md-marker'))).toBeGreaterThan(await x(block(words).locator('.md-bullet-text')))
    }
    expect(await x(block('عنصر في').locator('.md-marker'))).toBeGreaterThan(await x(block('عنصر أعمق').locator('.md-marker')))
    // The table's first column is its rightmost.
    expect(await x(bubble.getByText('اسم', { exact: true }))).toBeGreaterThan(await x(bubble.getByText('حجم', { exact: true })))

    // The message box: Arabic starts at its right edge, English at its left one, and the placeholder stays there.
    const field = page.locator('.composer-input')
    await field.fill('Hello')
    await startsLeft(field)
    await field.fill('')
    expect(await direction(field)).toBe('ltr')
    await shoot(page.locator('.composer'), test.info().outputPath('empty.png'))
    await field.fill('مرحبا')
    await startsRight(field)

    // A skill amid the Arabic keeps its capsule in one piece, in the box and in the bubble it is sent to.
    await field.fill('استخدم ')
    await field.pressSequentially('/')
    await expect(page.getByRole('listbox', { name: 'Commands' }).getByRole('option')).toHaveCount(1)
    await field.press('Enter')
    await field.pressSequentially('الآن')
    await expect(field.locator('.command-capsule')).toHaveCount(1)
    await startsRight(field)
    await shoot(page.locator('.composer'), test.info().outputPath('box.png'))
    await field.press('Enter')
    const sent = page.locator('.bubble.user', { hasText: 'استخدم' })
    await expect(sent.locator('.command-capsule')).toHaveCount(1)
    const [bubbleBox, capsule] = [(await sent.boundingBox())!, (await sent.locator('.command-capsule').boundingBox())!]
    expect(capsule.x).toBeGreaterThan(bubbleBox.x)
    expect(capsule.x + capsule.width).toBeLessThan(bubbleBox.x + bubbleBox.width)

    // Two lines of one message each go their own way.
    await field.fill('مرحبا\nA longer line in English')
    await field.press('Enter')
    const lines = page.locator('.bubble.user', { hasText: 'A longer line' })
    await expect(lines).toHaveCount(1)
    await startsRight(lines)
    const [edge, english] = await lines.evaluate((element) => {
      const range = document.createRange()
      range.selectNodeContents(element)
      return [element.getBoundingClientRect().left + parseFloat(getComputedStyle(element).paddingLeft), [...range.getClientRects()].at(-1)!.left]
    })
    expect(Math.abs(english! - edge!)).toBeLessThan(2)
    await expect(page.locator('.bubble.agent', { hasText: 'A longer line' })).toHaveCount(1)
    await shoot(page.locator('.transcript'), test.info().outputPath('sent.png'))
  } finally {
    if (botId) await api(page, 'deleteBot', { botId }).catch(() => {})
    if (skillId) await api(page, 'removeSkill', { id: skillId }).catch(() => {})
    await browser.close()
  }
})
