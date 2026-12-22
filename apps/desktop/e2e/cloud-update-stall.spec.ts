import { test, expect } from '@playwright/test'
import { attach, e2eModule } from './sandbox.ts'

// The window loads it from the dev server, which serves files under apps/ by path.
const fixture = e2eModule('cloud-update-stall-fixture.tsx')
type Fixture = typeof import('./cloud-update-stall-fixture.tsx')

test("a cloud computer's update that never lands stops reading as updating (#802)", async () => {
  const { browser, page } = await attach()
  const host = (version: string | null) => page.evaluate(async ([path, v]) => {
    const { setHost } = await import(path!) as Fixture
    setHost(v)
  }, [fixture, version] as const)
  try {
    await page.evaluate(async (path) => {
      const { mount } = await import(path) as Fixture
      ;(window as unknown as { unmountStall: () => void }).unmountStall = mount(1500)
    }, fixture)
    const layer = page.locator('.e2e-cloud-stall')
    const card = layer.locator('.update-needed')
    const status = layer.locator('.e2e-cloud-status')
    // While the cloud updates it: the spinner and "is updating".
    await expect(card.getByText('Your cloud computer is updating…')).toBeVisible()
    await expect(card.locator('.spinner')).toBeVisible()
    await expect(status).toHaveText('Updating…')
    // Past its wait: no spinner, it says the update didn't land and where to report it.
    await expect(card.getByText("Your cloud computer didn't update")).toBeVisible()
    await expect(card).toContainText("hasn't moved to Codync")
    await expect(card).toContainText('use Report an issue in Settings.')
    await expect(card.locator('.spinner')).toHaveCount(0)
    await expect(status).toHaveText('Needs update')
    // It drops the link while it restarts, then comes back still old: the wait starts again.
    await host(null)
    await host('2.0.0')
    await expect(card.getByText('Your cloud computer is updating…')).toBeVisible()
    await expect(card.getByText("Your cloud computer didn't update")).toBeVisible()
    // Back on a new enough host: the card goes.
    await host('9.0.0')
    await expect(card).toHaveCount(0)
    await expect(status).toHaveText('Connected')
  } finally {
    await page.evaluate(async (path) => {
      ;(window as unknown as { unmountStall?: () => void }).unmountStall?.()
      const { unmount } = await import(path) as Fixture
      unmount()
    }, fixture)
    await browser.close()
  }
})
