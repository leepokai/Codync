import { test } from '@playwright/test'
import { spawn } from 'node:child_process'
import { attach } from './sandbox.ts'

for (const [i, churn] of [false, true, false, true].entries()) {
  test(`${i} reload, containers ${churn}`, async () => {
    test.setTimeout(240_000)
    const { browser, page } = await attach()
    let errors = 0
    page.on('console', (m) => { if (m.text().includes('ERR_NETWORK_CHANGED')) errors++ })
    const loop = churn ? spawn('bash', ['-c', 'while :; do docker run --rm hello-world >/dev/null 2>&1; done'], { detached: true }) : null
    const rounds: string[] = []
    for (let n = 0; n < 15; n++) {
      errors = 0
      await page.reload()
      const drawn = await page.locator('#root > *').first().waitFor({ timeout: 8_000 }).then(() => true, () => false)
      rounds.push(`${drawn ? 'drawn' : 'BLANK'}:${errors}`)
    }
    if (loop?.pid) process.kill(-loop.pid)
    console.log(`CHURN containers=${churn} ${rounds.join(' ')}`)
    await page.waitForTimeout(3_000)
    await page.reload()
    await browser.close()
  })
}
