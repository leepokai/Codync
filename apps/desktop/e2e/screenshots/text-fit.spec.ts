import { expect, type Page } from '@playwright/test'
import { chatWindowMinHeight } from '../../src/shared/chat-layout.ts'
import { isOtherWindow, show, test } from './demo.ts'
import { screens } from './screens.ts'
import { textProblems } from './text-fit.ts'

// Every screen of the list with its texts measured (text-fit.ts), where they have the least room: the window at its
// narrowest, just wide enough for a panel beside the view, in between and wide; the default and the largest text; and
// the languages whose words are the longest. In the story as it is, then in long words (playwright.config.ts).

const LOOKS = [
  { width: 688, size: 12, language: 'en' }, { width: 688, size: 18, language: 'en' }, { width: 688, size: 18, language: 'de' },
  { width: 985, size: 12, language: 'en' }, { width: 985, size: 18, language: 'en' }, { width: 985, size: 18, language: 'de' },
  { width: 1180, size: 18, language: 'en' }, { width: 1440, size: 12, language: 'ru' },
]
/** The looks of a window whose size no one can change. */
const TEXTS = LOOKS.filter(({ size, language }, i) => LOOKS.findIndex((look) => look.size === size && look.language === language) === i)

/** How much of the longest page in the window is a scroll away. */
const further = (page: Page) => page.evaluate(() => Math.max(0, ...Array.from(document.querySelectorAll('*'), (el) =>
  /auto|scroll/.test(getComputedStyle(el).overflowY) ? el.scrollHeight - el.clientHeight : 0)))

for (const [name, open] of Object.entries(screens)) {
  test(name, async ({ page }, info) => {
    test.slow()
    await open(page)
    const fixed = isOtherWindow(page) ? page.viewportSize() : null
    for (const { width, size, language } of fixed ? TEXTS : LOOKS) {
      const measured = async (height: number) => {
        const look = { width: fixed?.width ?? width, height, size, language }
        await show(page, look)
        const name = `${look.width} by ${height}, text ${size}, ${language}`
        const problems = await textProblems(page)
        if (problems.length) await page.screenshot({ path: info.outputPath(`${name}.png`) })
        expect.soft(problems, name).toEqual([])
      }
      // The window at its lowest, then tall enough for what is further down on its page.
      const lowest = fixed?.height ?? chatWindowMinHeight
      await measured(lowest)
      const more = await further(page)
      if (more) await measured(lowest + more)
    }
  })
}
