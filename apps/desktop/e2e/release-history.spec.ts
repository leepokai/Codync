import { test, expect, type Page } from '@playwright/test'
import { attach, useEnglish } from './sandbox.ts'

useEnglish()

// The public releases, answered by a fixture so the spec never depends on GitHub's API or rate limit
// (apps/desktop/src/renderer/lib/release-history.ts).
const RELEASES = /^https:\/\/api\.github\.com\/repos\/leepokai\/Codync\/releases\?per_page=100$/
const CACHE = 'releaseHistoryCache'

type GithubRelease = {
  tag_name: string
  draft: boolean
  prerelease: boolean
  published_at: string
  body: string
}

const githubRelease = (version: string, body: string, day: number): GithubRelease => ({
  tag_name: `v${version}`,
  draft: false,
  prerelease: false,
  published_at: new Date(Date.UTC(2026, 0, day)).toISOString(),
  body,
})

/** This app's version and the three versions the fixtures use: one newer, the installed one, and an older one. */
async function versions(page: Page) {
  const installed = await page.evaluate(() => window.codync.appVersion)
  const [major, minor, patch] = installed.split('.').map(Number)
  return {
    installed,
    newer: `${major}.${minor}.${patch + 1}`,
    older: patch > 0 ? `${major}.${minor}.${patch - 1}` : `${major}.${Math.max(minor - 1, 0)}.2`,
  }
}

/** Loads the page again with no kept release history, so the spec's route is the only answer. */
async function fresh(page: Page) {
  await page.evaluate((key) => localStorage.removeItem(key), CACHE)
  await page.reload()
  await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
}

async function showUpdates(page: Page) {
  await page.locator('.nav-rail [data-page="settings"]').click()
  await page.locator('.settings-sidebar').getByRole('button', { name: 'Updates', exact: true }).click()
  await expect(page.getByRole('heading', { name: 'Release history' })).toBeVisible()
}

async function serve(page: Page, releases: GithubRelease[] | 'failed') {
  await page.unroute(RELEASES)
  await page.route(RELEASES, (route) => releases === 'failed'
    ? route.fulfill({ status: 500, contentType: 'application/json', body: '{}' })
    : route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(releases) }))
}

const rows = (page: Page) => page.locator('.release-entry')
const summary = (page: Page, version: string) => rows(page).filter({ has: page.getByText(version, { exact: true }) }).locator('.release-summary')

test('the release history lists versions newest first, marks installed and available, and reads any version', async () => {
  const { browser, page } = await attach()
  try {
    const { installed, newer, older } = await versions(page)
    // Answered only after the loading state is on screen, so that state is seen rather than raced.
    let answer!: () => void
    const gate = new Promise<void>((resolve) => { answer = resolve })
    await page.unroute(RELEASES)
    await page.route(RELEASES, async (route) => {
      await gate
      const body = [
        githubRelease(installed, `Notes for the installed release ${installed}.`, 10),
        githubRelease(older, `Notes from the older release ${older}.`, 2),
        githubRelease(newer, [
          '## What changed',
          '- **Faster** sync, with `code` spans.',
          '- See the [release docs](https://github.com/leepokai/Codync/releases).',
          '- A [local file](/etc/passwd) stays text.',
          '<img src=x onerror="window.releaseHistoryPwned = true">',
          '<script>window.releaseHistoryPwned = true</script>',
        ].join('\n'), 20),
      ]
      await route.fulfill({ status: 200, contentType: 'application/json', body: JSON.stringify(body) })
    })
    await fresh(page)
    await showUpdates(page)

    await expect(page.getByText('Loading release history…', { exact: true })).toBeVisible()
    answer()
    await expect(rows(page)).toHaveCount(3)

    // Newest first, by version, whatever order GitHub answered in.
    await expect(page.locator('.release-version')).toHaveText([newer, installed, older])
    await expect(summary(page, newer)).toContainText('Available')
    await expect(summary(page, installed)).toContainText('Installed')
    await expect(summary(page, older)).toContainText(older)
    // The newest release is open: its notes, drawn as Markdown, with no HTML run and no non-web link.
    const newest = rows(page).filter({ has: page.getByText(newer, { exact: true }) })
    await expect(summary(page, newer)).toHaveAttribute('aria-expanded', 'true')
    await expect(newest.getByText('What changed', { exact: true })).toBeVisible()
    await expect(newest.getByText('Faster', { exact: true })).toBeVisible()
    await expect(newest.locator('a', { hasText: 'release docs' })).toHaveAttribute('href', 'https://github.com/leepokai/Codync/releases')
    await expect(newest.getByText('local file', { exact: true })).toBeVisible()
    await expect(newest.locator('a', { hasText: 'local file' })).toHaveCount(0)
    await expect(newest.locator('img')).toHaveCount(0)
    await expect(newest.locator('script')).toHaveCount(0)
    expect(await page.evaluate(() => (window as unknown as { releaseHistoryPwned?: boolean }).releaseHistoryPwned)).toBeUndefined()
    // Every row names its release date.
    await expect(newest.locator('time')).toHaveAttribute('datetime', new Date(Date.UTC(2026, 0, 20)).toISOString())

    // An older version opens in place, even while a newer release is available.
    await summary(page, older).click()
    await expect(summary(page, older)).toHaveAttribute('aria-expanded', 'true')
    await expect(rows(page).filter({ has: page.getByText(older, { exact: true }) }).getByText(`Notes from the older release ${older}.`)).toBeVisible()
    await expect(newest.getByText('What changed')).toBeHidden()
  } finally {
    await page.unroute(RELEASES)
    await page.evaluate((key) => localStorage.removeItem(key), CACHE).catch(() => {})
    await browser.close()
  }
})

test('a release is readable when no update is pending', async () => {
  const { browser, page } = await attach()
  try {
    const { installed, older } = await versions(page)
    await serve(page, [
      githubRelease(installed, 'The release installed here.', 10),
      githubRelease(older, 'An older release, still worth reading.', 2),
    ])
    await fresh(page)
    await showUpdates(page)

    await expect(rows(page)).toHaveCount(2)
    await expect(page.getByText('Available', { exact: true })).toHaveCount(0)
    await expect(summary(page, installed)).toContainText('Installed')

    await summary(page, older).click()
    await expect(rows(page).filter({ has: page.getByText(older, { exact: true }) }).getByText('An older release, still worth reading.')).toBeVisible()
  } finally {
    await page.unroute(RELEASES)
    await page.evaluate((key) => localStorage.removeItem(key), CACHE).catch(() => {})
    await browser.close()
  }
})

test("a failed release feed leaves the update controls alone and offers Retry", async () => {
  const { browser, page } = await attach()
  try {
    const { installed } = await versions(page)
    await serve(page, 'failed')
    await fresh(page)
    await showUpdates(page)

    await expect(page.getByText("Couldn't load release history.", { exact: true })).toBeVisible()
    await expect(page.getByRole('button', { name: 'Retry', exact: true })).toBeVisible()
    // The updater itself is untouched: its version row and switches are still there.
    await expect(page.locator('.value-row').getByText(installed, { exact: true })).toBeVisible()
    await expect(page.getByRole('switch', { name: 'Automatically check for updates' })).toBeVisible()

    await serve(page, [githubRelease(installed, 'Loaded after a retry.', 10)])
    await page.getByRole('button', { name: 'Retry', exact: true }).click()
    await expect(rows(page)).toHaveCount(1)
    await expect(page.getByText("Couldn't load release history.", { exact: true })).toBeHidden()
  } finally {
    await page.unroute(RELEASES)
    await page.evaluate((key) => localStorage.removeItem(key), CACHE).catch(() => {})
    await browser.close()
  }
})

test('an empty feed says so without touching the update controls', async () => {
  const { browser, page } = await attach()
  try {
    await serve(page, [])
    await fresh(page)
    await showUpdates(page)

    await expect(page.getByText('No releases have been published yet.', { exact: true })).toBeVisible()
    await expect(rows(page)).toHaveCount(0)
    await expect(page.getByRole('switch', { name: 'Automatically check for updates' })).toBeVisible()
  } finally {
    await page.unroute(RELEASES)
    await page.evaluate((key) => localStorage.removeItem(key), CACHE).catch(() => {})
    await browser.close()
  }
})

test('a kept list stays readable when the feed cannot be reached, and says it is not current', async () => {
  const { browser, page } = await attach()
  try {
    const { installed, older } = await versions(page)
    await page.evaluate(([key, value]) => localStorage.setItem(key, value), [CACHE, JSON.stringify({
      releases: [
        { version: installed, date: new Date(Date.UTC(2026, 0, 10)).toISOString(), notes: 'Kept notes.' },
        { version: older, date: new Date(Date.UTC(2026, 0, 2)).toISOString(), notes: 'Older kept notes.' },
      ],
      fetchedAt: Date.now() - 7 * 60 * 60_000,
    })] as const)
    await serve(page, 'failed')
    await page.reload()
    await expect(page.locator('.nav-rail')).toBeVisible({ timeout: 30_000 })
    await showUpdates(page)

    // The kept releases show at once; the failed refresh is a note under them, not a replacement.
    await expect(rows(page)).toHaveCount(2)
    await expect(page.getByText("Couldn't load release history.", { exact: true })).toBeVisible()
    await expect(summary(page, installed)).toContainText('Installed')
  } finally {
    await page.unroute(RELEASES)
    await page.evaluate((key) => localStorage.removeItem(key), CACHE).catch(() => {})
    await browser.close()
  }
})
