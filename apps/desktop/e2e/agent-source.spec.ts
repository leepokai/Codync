import { test, expect } from '@playwright/test'
import { chmodSync, rmSync, writeFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { agents, appPage, attach, e2eModule, NO_STAND_INS, openPage } from './sandbox.ts'

// The stand-in opencode leads the sandbox host's search path only while its test runs. It answers its version alone, so
// the page's sign-in check fails and the host remembers no sign-in of it.
const standIn = resolve(__dirname, '../../../host/tests/fixtures/bin/opencode')
// The window loads it from the dev server, which serves files under apps/ by path.
const fixture = e2eModule('agent-source-fixture.tsx')

test("OpenCode's page says that another build runs in place of a 1.x, and that a 2.x runs itself", async () => {
  test.skip(process.platform === 'win32', NO_STAND_INS)
  const { browser, page } = await attach()
  const source = page.locator('.modal-content .card-section', { hasText: 'Where it comes from' })
  try {
    for (const [version, runs, builds] of [
      ['1.19.6', 'Codync runs the ACP build in place of this CLI until you update the CLI.', 1],
      ['2.7.0', "Codync runs the CLI's own ACP mode.", 0],
    ] as const) {
      writeFileSync(standIn, `#!/bin/sh\n[ "$1" = --version ] && echo ${version}\n`)
      chmodSync(standIn, 0o755)
      // Never an OpenCode this computer has.
      await expect.poll(async () => (await agents(page)).find((a) => a.id === 'opencode')?.path).toBe(standIn)
      await openPage(page, 'Marketplace')
      await appPage(page).locator('.agent-card[title="OpenCode"]').click()
      await expect(source).toContainText(`${version} · Your own`)
      await expect(source).toContainText(runs)
      await expect(source.getByText('ACP build', { exact: true })).toHaveCount(builds)
      await page.keyboard.press('Escape')
      await expect(source).toHaveCount(0)
    }
  } finally {
    rmSync(standIn, { force: true })
    await page.reload().catch(() => {}) // Leaves Marketplace, and reads the agents again without the stand-in.
    await browser.close()
  }
})

// On a sandbox, opening an agent whose build uses its CLI would start that build, a real agent.
test('an agent on a build says whether it runs in place of the installed CLI or uses it', async () => {
  const { browser, page } = await attach()
  const source = page.locator('.e2e-agent-source')
  const unmount = () => page.evaluate(() => (window as unknown as { unmountSource?: () => void }).unmountSource?.())
  try {
    for (const [replacesCli, runs] of [
      [true, 'Codync runs the ACP build in place of this CLI until you update the CLI.'],
      [undefined, 'Codync runs the ACP build, which uses this CLI.'],
    ] as const) {
      await page.evaluate(async ([module, replacesCli]) => {
        const { mount } = await import(module) as typeof import('./agent-source-fixture.tsx')
        ;(window as unknown as { unmountSource: () => void }).unmountSource = mount({
          cli: { path: '/opt/homebrew/bin/agent', version: '1.19.6', addedBy: 'computer' },
          build: { id: 'agent-acp', version: '2.7.0', launch: 'download', downloaded: true },
          runs: 'build',
          replacesCli,
        })
      }, [fixture, replacesCli] as const)
      await expect(source).toContainText('agent-acp 2.7.0')
      await expect(source).toContainText(runs)
      await unmount()
    }
  } finally {
    await unmount()
    await browser.close()
  }
})
