import { expect, test } from '@playwright/test'
import { chatWindowMinWidth } from '../src/shared/chat-layout.ts'
import { attach, openPage, setPref, setViewport, withPrefs } from './sandbox.ts'

test('Computers keeps the localized private relay guide in reach at minimum width', async () => {
  const { browser, page } = await attach()
  const cdp = await page.context().newCDPSession(page)
  const restore = await withPrefs(page, { appLanguage: 'en' })
  try {
    await openPage(page, 'Computers')
    for (const width of [1200, chatWindowMinWidth]) {
      await setViewport(cdp, width, 760)
      for (const [language, name] of [['en', 'Private relay setup guide'], ['zh', '私人中继部署指南'], ['zh-Hant', '私人中繼部署指南']] as const) {
        await setPref(page, 'appLanguage', language)
        const guide = page.getByRole('button', { name, exact: true }).first()
        await guide.scrollIntoViewIfNeeded()
        await expect(guide).toBeInViewport({ ratio: 1 })
        expect(await guide.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true)
      }
    }
  } finally {
    await cdp.send('Emulation.clearDeviceMetricsOverride')
    await restore()
    await browser.close()
  }
})
