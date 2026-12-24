import { expect, test } from '@playwright/test'
import { textProblems } from './text-fit.ts'

// What the ruler (text-fit.ts) says of the mistakes it is there for, each on a page of its own, and that it lets the
// right ones be.

const LONG = 'Weekly pace report for the whole Ship room'
const pill = 'background: #ddd; border-radius: 9px; padding: 2px 8px'
const row = 'display: flex; gap: 4px; width: 200px'
const line = 'display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 1; overflow: hidden; word-break: break-all'

const wrong: [what: string, html: string, says: RegExp][] = [
  ['a title over the button beside it', `<div style="${row}"><b style="white-space: nowrap; flex: none; width: 120px">${LONG}</b><button aria-label="Share" style="width: 40px; height: 24px"></button></div>`, /lies over the button Share|Share lies over/],
  ['a title over a text beside it', `<div style="${row}"><b style="white-space: nowrap; width: 80px; flex: none">${LONG}</b><i>Running</i></div>`, /lies over "/],
  ['words wider than their pill', `<div style="${pill}; width: 100px; white-space: nowrap">${LONG}</div>`, /sticks out of <div>/],
  ['a line that ends in the middle of a letter', `<div style="width: 100px; overflow: hidden; white-space: nowrap">${LONG}</div>`, /is cut off by/],
  ['a word cut off before the "…" of its lines', `<div style="width: 100px; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 2; overflow: hidden">Genehmigungsanfrage von Pacer</div>`, /is cut off by/],
  ['a second line under the "…"', `<div style="width: 100px; padding: 8px; display: -webkit-box; -webkit-box-orient: vertical; -webkit-line-clamp: 1; overflow: hidden">${LONG}</div>`, /shows under its "…"/],
  ['the app\'s own words cut short', `<div style="width: 60px; ${line}">Notifications</div>`, /is the app's own, and is cut short/],
  ['the app\'s own words with a number cut short', `<div style="width: 60px; ${line}">2 connected</div>`, /is the app's own, and is cut short/],
  ['a name with no room but for its "…"', `<div style="width: 16px; ${line}">${LONG}</div>`, /has no room but for its "…"/],
  ['words down a column a few letters wide', `<div style="width: 30px">${LONG}</div>`, /runs down a column/],
  ['a line above the start of its list', `<div style="height: 80px; overflow-y: auto"><p style="margin-top: -30px">${LONG}</p>${`<p>${LONG}</p>`.repeat(4)}</div>`, /starts .* above <div>, where no scrolling reaches/],
  ['a menu that hangs out of the window', `<style>body { margin: 0; height: 100vh; overflow: hidden }</style><div style="position: fixed; top: calc(100vh - 30px)"><p style="margin: 0; height: 40px">Sent</p><p>${LONG}</p></div>`, /is out of the window, where no scrolling reaches/],
  ['a list pressed into a slit', `<div style="height: 20px; overflow-y: auto">${`<p>${LONG}</p>`.repeat(4)}</div>`, /shows only 20 of its/],
  ['an icon pressed flat', `<div style="${row}"><span data-symbol="gear" style="width: 16px; height: 16px; flex: 0 1 4px; min-width: 0; background: #333"></span></div>`, /the icon gear is squeezed from 16 to 4/],
  ['a hint that ends in the middle of a letter', `<input placeholder="${LONG}" style="width: 90px">`, /is cut off by .* in its field/],
]
for (const [what, html, says] of wrong) {
  test(`${what} is a problem`, async ({ page }) => {
    await page.setContent(html)
    expect(await textProblems(page)).toEqual([expect.stringMatching(says)])
  })
}

test('what wraps, ends in "…", scrolls, lies under a sheet or past a round corner or is only read out is none', async ({ page }) => {
  await page.setContent(`
    <div style="${row}"><b style="min-width: 0; ${line}">${LONG}</b><button aria-label="Share" style="flex: none; width: 40px; height: 24px"></button></div>
    <p style="${pill}; width: 100px">${LONG}</p>
    <pre style="width: 100px; overflow-x: auto">${LONG}</pre>
    <p style="width: 126px; overflow: hidden; white-space: pre-wrap">${LONG}</p>
    <input placeholder="Notifications" style="width: 60px; text-overflow: ellipsis">
    <span style="position: absolute; width: 1px; height: 1px; overflow: hidden; white-space: nowrap">${LONG}</span>
    <div style="position: relative; height: 40px; width: 300px"><span>${LONG}</span><div style="position: absolute; inset: 0; background: #fff">Sent</div></div>
    <div style="position: relative; height: 40px; width: 300px"><span style="position: absolute; left: 36px; top: -6px">Running</span><button aria-label="Fold" style="position: absolute; left: 0; top: 0; width: 40px; height: 40px; background: none; border: 0; border-radius: 50%"></button></div>`)
  expect(await textProblems(page)).toEqual([])
})
