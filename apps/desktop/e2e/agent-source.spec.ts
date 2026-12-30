import { test, expect } from '@playwright/test'
import { attach, e2eModule } from './sandbox.ts'

// The window loads it from the dev server, which serves files under apps/ by path.
const fixture = e2eModule('agent-source-fixture.tsx')

test('an agent whose installed CLI is too old says that another build runs in its place', async () => {
  const { browser, page } = await attach()
  try {
    await page.evaluate(async (module) => {
      const { mount } = await import(module) as typeof import('./agent-source-fixture.tsx')
      ;(window as unknown as { unmountSource: () => void }).unmountSource = mount('opencode', {
        cli: { path: '/opt/homebrew/bin/opencode', version: '1.19.6', addedBy: 'computer' },
        build: { id: 'opencode', version: '2.7.0', launch: 'download', downloaded: true },
        runs: 'build',
        replacesCli: true,
      })
    }, fixture)
    const source = page.locator('.e2e-agent-source')
    await expect(source).toContainText('1.19.6')
    await expect(source).toContainText('opencode 2.7.0')
    await expect(source).toContainText('Codync runs the ACP build in place of this CLI until you update the CLI.')
    await expect(source).not.toContainText('which uses this CLI')
  } finally {
    await page.evaluate(() => (window as unknown as { unmountSource?: () => void }).unmountSource?.())
    await browser.close()
  }
})
