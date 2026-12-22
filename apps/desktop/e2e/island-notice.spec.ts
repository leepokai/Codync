import { test, expect } from '@playwright/test'
import { attach, e2eModule } from './sandbox.ts'

// The window loads it from the dev server, which serves files under apps/ by path.
const fixture = e2eModule('island-notice-fixture.tsx')

const cases = [
  { away: false, end: 'idle', shows: true },
  { away: true, end: 'idle', shows: false },
  { away: false, end: 'failed', shows: true },
  { away: true, end: 'failed', shows: false },
] as const

for (const { away, end, shows } of cases) {
  test(`a ${end === 'idle' ? 'done' : 'failed'} notice for a turn ${away ? 'outside' : 'in'} the bot's own chat ${shows ? 'shows' : 'leaves out'} that chat's last message (#588)`, async () => {
    const { browser, page } = await attach()
    try {
      await page.evaluate(async ({ path, away, end }) => {
        const { mount } = await import(path) as typeof import('./island-notice-fixture.tsx')
        ;(window as unknown as { unmountIsland: () => void }).unmountIsland = mount(away, end)
      }, { path: fixture, away, end })
      const notice = page.locator('.e2e-island-notice')
      await expect(notice.getByText(end === 'idle' ? 'Claude Code is done' : 'Writer stopped.')).toBeVisible()
      await expect(notice.getByRole('button', { name: 'OK', exact: true })).toBeVisible()
      await expect(notice.getByText('Old reply in its own chat')).toHaveCount(shows ? 1 : 0)
    } finally {
      await page.evaluate(() => (window as unknown as { unmountIsland?: () => void }).unmountIsland?.())
      await browser.close()
    }
  })
}
