import { test, expect, type Locator, type Page } from '@playwright/test'
import { animationsDone, attach, e2eModule, withPrefs } from './sandbox.ts'

// Which computer a new group is made on, and who it can take in there (docs/features/groups-across-computers/making-one.md),
// in the app's own form. The rule itself is tested on the cases all apps share (src/shared/group-home.test.ts).
const fixture = e2eModule('new-group-fixture.tsx')
type Fixture = typeof import('./new-group-fixture.tsx')

/** The form for Mini, Book (one network) and Work (another, unless they are `together`), which `run` gets; gone once it is over.
 * `mini`: another name for Mini. `studio`: with a fourth one that the app doesn't reach. */
async function newGroup(run: (form: Locator, page: Page) => Promise<void>, { together = false, studio = false, language = 'en', mini = 'Mini' } = {}) {
  const { browser, page } = await attach()
  const restore = await withPrefs(page, { appLanguage: language })
  try {
    await page.evaluate(async ([path, made]) => {
      const { mount } = await import(path) as Fixture
      ;(window as unknown as { unmountNewGroup: () => void }).unmountNewGroup = mount(made)
    }, [fixture, { together, studio, mini }] as const)
    const form = page.locator('.create-sheet')
    await animationsDone(form)
    await run(form, page)
  } finally {
    await page.evaluate(() => (window as unknown as { unmountNewGroup?: () => void }).unmountNewGroup?.())
    await restore()
    await browser.close()
  }
}

const bot = (form: Locator, name: string, computer: string) => form.locator(`.group-choice[aria-description^="On ${computer}"]`, { hasText: name })
const create = (form: Locator) => form.getByRole('button', { name: 'Create', exact: true })
const footer = (form: Locator) => form.locator('.create-footer')
const says = (form: Locator) => footer(form).getByRole('status')
/** What the footer shows, without all else its texts can say, which only keeps their room. */
const shown = { useInnerText: true }
const asked = (page: Page) => page.evaluate(async (path) => ((await import(path)) as Fixture).asked(), fixture)
const move = (page: Page, computer: string, to: Parameters<Fixture['move']>[1]) =>
  page.evaluate(async ([path, computer, to]) => ((await import(path)) as Fixture).move(computer, to), [fixture, computer, to] as const)
/** Where every row is in the form, however far it is scrolled, and where the footer under it is. */
const places = (form: Locator) => form.evaluate((el) => {
  const scrolled = el.querySelector('.card-form')!.scrollTop
  const rows = [...el.querySelectorAll('.group-choice')].map((row) => row.getBoundingClientRect().top + scrolled)
  return [...rows, el.querySelector('.create-footer')!.getBoundingClientRect().top]
})

test('a new group goes to a computer that one of its bots is on, and its menu has only those', async () => {
  await newGroup(async (form, page) => {
    // Every computer's bots from the start, each under its name, and no computer before one of them is picked.
    await expect(form.locator('.group-choice')).toHaveText(['Scout', 'Writer', 'Scout', 'Tests', 'Deploy'])
    for (const computer of ['Mini', 'Book', 'Work']) await expect(form.locator('.card-form').getByText(computer, { exact: true })).toBeVisible()
    await expect(footer(form)).toContainText('Pick a bot first', shown)
    await expect(says(form)).toBeEmpty()
    await expect(create(form)).toBeDisabled()
    const before = await places(form)

    await bot(form, 'Scout', 'Book').click()
    await expect(says(form)).toHaveText('The group works only while Book is on and awake.')
    await expect(footer(form).getByRole('button', { name: 'Book' }), 'nothing to choose').toHaveCount(0)
    await bot(form, 'Writer', 'Mini').click()
    await bot(form, 'Scout', 'Mini').click()
    await expect(says(form), 'the first one picked stays the default').toHaveText('The group works only while Book is on and awake.')
    await footer(form).getByRole('button', { name: 'Book' }).click()
    await expect(page.getByRole('menuitemradio')).toHaveText(['Book', 'Mini'])
    await page.getByRole('menuitemradio', { name: 'Mini' }).click()
    await expect(says(form)).toHaveText('The group works only while Mini is on and awake.')
    expect(await places(form), 'no row moved').toEqual(before)

    // With Mini's bots gone again, so is the choice of it.
    for (const name of ['Writer', 'Scout']) await bot(form, name, 'Mini').click()
    await expect(says(form)).toHaveText('The group works only while Book is on and awake.')
    await expect(footer(form).getByRole('button', { name: 'Book' })).toHaveCount(0)
    await create(form).click()
    await expect.poll(() => asked(page)).toEqual([{ on: 'book', name: 'Scout', members: ['book-scout'] }])
  })
})

test('no row moves as a name that is said on one line takes two in the menu', async () => {
  const mini = 'Studio-Mac-mini-upstairs'
  await newGroup(async (form, page) => {
    const before = await places(form)
    const menu = (name: string) => footer(form).getByRole('button', { name })
    await bot(form, 'Scout', mini).click()
    expect(await places(form), 'said').toEqual(before)
    await bot(form, 'Tests', 'Book').click()
    expect(await places(form), 'in the menu').toEqual(before)
    const twoLines = (await menu(mini).boundingBox())!.height
    await menu(mini).click()
    await page.getByRole('menuitemradio', { name: 'Book' }).click()
    expect((await menu('Book').boundingBox())!.height, 'a name on one line').toBeLessThan(twoLines)
    expect(await places(form), 'another one chosen').toEqual(before)
  }, { mini })
})

test("a computer's name that is a word of the app's is not translated", async () => {
  await newGroup(async (form, page) => {
    await expect(footer(form), 'the form is in German').toContainText('Zuerst einen Bot wählen', shown)
    for (const name of ['Writer', 'Deploy']) await form.locator('.group-choice', { hasText: name }).click()
    await footer(form).getByRole('button', { name: 'Mini' }).click()
    await expect(page.getByRole('menuitemradio')).toHaveText(['Mini', 'Work'])
    await page.getByRole('menuitemradio', { name: 'Work' }).click()
    await expect(footer(form).getByRole('button', { name: 'Work' })).toBeVisible()
  }, { together: true, language: 'de' })
})

test('two bots of the same name join as the ones of their own computers', async () => {
  await newGroup(async (form, page) => {
    await bot(form, 'Scout', 'Mini').click()
    await bot(form, 'Scout', 'Book').click()
    await expect(form.getByText('A bot on another computer takes part once you allow it there.')).toBeVisible()
    await create(form).click()
    await expect.poll(() => asked(page)).toEqual([{ on: 'mini', name: 'Scout, Scout', members: ['mini-scout'], remoteMembers: [{ id: 'scout@book.home' }] }])
  })
})

test('a bot whose computer shares no network with the picked ones is dimmed and says why, until nobody is picked', async () => {
  await newGroup(async (form) => {
    const deploy = bot(form, 'Deploy', 'Work')
    const why = "Mini and Work aren't in the same network. Set it up on a computer: Codync → Settings → Network"
    const note = form.locator('.members-notes').getByText(why)
    await expect(deploy).toBeEnabled()
    await bot(form, 'Scout', 'Mini').click()
    await expect(deploy).toBeDisabled()
    await expect(deploy).toHaveAccessibleDescription(`On Work. ${why}`)
    // A click on it doesn't pick it: it brings the reason into sight.
    await form.locator('.card-form').evaluate((el) => el.scrollTo(0, 0))
    await deploy.click({ force: true })
    await expect(deploy).toHaveAttribute('aria-pressed', 'false')
    await expect(note).toBeInViewport()

    await bot(form, 'Scout', 'Mini').click()
    await expect(deploy).toBeEnabled()
    await expect(note).toHaveCount(0)
    await deploy.click()
    await expect(says(form)).toHaveText('The group works only while Work is on and awake.')
  })
})

test('a computer that falls asleep or stops knowing the other unpicks nothing and moves no row: Create goes off and says why', async () => {
  await newGroup(async (form, page) => {
    await bot(form, 'Scout', 'Book').click()
    await bot(form, 'Writer', 'Mini').click()
    await expect(create(form)).toBeEnabled()
    const before = await places(form)
    const stays = async () => {
      for (const [name, computer] of [['Scout', 'Book'], ['Writer', 'Mini']] as const) await expect(bot(form, name, computer)).toHaveAttribute('aria-pressed', 'true')
      expect(await places(form), 'no row moved').toEqual(before)
    }

    // Mini's host started again, and has heard nothing from Book since: offline, not a stranger.
    await move(page, 'Book', { asleep: true })
    await move(page, 'Mini', { says: { online: false, agents: [] } })
    await expect(says(form)).toHaveText('The group works only while Mini is on and awake.')
    await footer(form).getByRole('button', { name: 'Mini' }).click()
    await expect(page.getByRole('menuitemradio', { name: 'Book (offline)' })).toBeDisabled()
    await page.keyboard.press('Escape')
    await stays()
    await move(page, 'Mini', { asleep: true })
    await expect(says(form)).toHaveText('Connect Book to create the group.')
    await expect(create(form)).toBeDisabled()
    await stays()

    // Both are back, and Mini no longer takes Book for the user's own.
    await move(page, 'Book', {})
    await move(page, 'Mini', { says: { own: false } })
    await expect(says(form)).toHaveText('Sign in to the same account on Mini and Book, and turn on Reach from anywhere on both.')
    await expect(create(form)).toBeDisabled()
    await stays()
    await move(page, 'Mini', { says: { own: true } })
    await expect(says(form)).toHaveText('The group works only while Book is on and awake.')
    await expect(create(form)).toBeEnabled()
    await stays()
  })
})

test('the bots of a computer only others know stay, and stay picked, while the one that told of them is away', async () => {
  await newGroup(async (form, page) => {
    const editor = bot(form, 'Editor', 'studio')
    await bot(form, 'Scout', 'Book').click()
    await editor.click()
    const before = await places(form)
    await move(page, 'Mini', { asleep: true })
    await expect(form.getByText('Asked once Mini is back'), 'the form has heard of it').toBeVisible()
    await expect(editor).toHaveAttribute('aria-pressed', 'true')
    expect(await places(form), 'no row moved').toEqual(before)
    await create(form).click()
    await expect.poll(() => asked(page)).toEqual([{ on: 'book', name: 'Scout, Editor', members: ['book-scout'], remoteMembers: [{ id: 'editor@studio.home' }] }])
  }, { studio: true })
})

test('who is on a computer only others know is said by one that is there, before one that is away', async () => {
  await newGroup(async (form, page) => {
    await move(page, 'Book', { names: ['Editor', 'Drafter'] })
    await move(page, 'Mini', { asleep: true })
    await expect(bot(form, 'Drafter', 'studio')).toBeVisible()
  }, { studio: true })
})
