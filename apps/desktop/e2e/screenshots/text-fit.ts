import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import type { Page } from '@playwright/test'

/** Words with each number in them as 0, and a phrase's gaps too: "2 connected" is the phrase "%d connected". */
const counted = (words: string) => words.replace(/\{\w+\}|%(\d+\$)?[@d]|\d+([.,]\d+)*/g, '0')

/** What the app says of its own, in every language: each phrase of the catalogs all apps share, `counted`, but for a name
 * the story gives someone (a bot called Reviewer). */
const CATALOGS = join(__dirname, '../../../ios/Kit/Sources/CodyncKit/Resources/Languages')
const json = (file: string): unknown => JSON.parse(readFileSync(file, 'utf8'))
const named = new Set<unknown>()
JSON.stringify(json(join(__dirname, '../../../../docs/reference/fixtures/ui-story.json')), (key, value) => { if (key === 'name') named.add(value); return value })
const own = new Set(readdirSync(CATALOGS).flatMap((file) => Object.entries(json(join(CATALOGS, file)) as Record<string, string>).flat()).filter((words) => !named.has(words)).map(counted))

/**
 * What is wrong with how the texts in `within` (a selector) lie in their boxes; nothing when all is right. Every line of
 * text, icon and button is measured where it shows, cut as its boxes cut it. A text may not
 *
 * - stick out of a box with a fill or a line of its own (a pill, a card, a button), nor out of `within`;
 * - lie over another text, an icon or a button;
 * - be cut anywhere but in an "…" (what scrolls may be cut: the rest is a scroll away), nor down to the "…" alone, nor
 *   at all when the app itself says it (one of its phrases), but for the hint in an empty field;
 * - lie outside the window, where no scrolling reaches it;
 * - run down a column a few letters wide;
 * - scroll through a slit of a line or two, while more of it is out of sight, nor start above what scrolls;
 *
 * and an icon may not be squeezed under the width it was given. What a menu, a sheet or a panel covers doesn't count.
 */
export async function textProblems(page: Page, within = 'body') {
  const { problems, cut } = await page.locator(within).filter({ visible: true }).first().evaluate(measure)
  return [...problems, ...cut.filter((words) => own.has(counted(words))).map((words) => `"${words}" is the app's own, and is cut short`)]
}

/** Runs in the page: what is wrong there, and the texts whose "…" leaves words out. */
function measure(root: Element) {
  type Box = { left: number; right: number; top: number; bottom: number }
  type Piece = { el: Element; what: string; kind: 'text' | 'picture' | 'button'; box: Box }
  /** Less than this is rounding, not a sight. */
  const SLACK = 0.75
  /** How much of a line's height a font leaves free above and below its letters, and of an icon's width its drawing. */
  const FREE_LINE = 0.2
  const FREE_ICON = 0.05
  /** A text of this many lines, none of them this wide (in ems), was given a sliver of a column. */
  const COLUMN_LINES = 4
  const COLUMN_WIDTH = 5
  /** What scrolls is at least this high (in ems), or as high as it holds. */
  const SCROLL_HEIGHT = 4

  const wide = (b: Box) => b.right - b.left
  const high = (b: Box) => b.bottom - b.top
  const both = (a: Box, b: Box): Box => ({ left: Math.max(a.left, b.left), right: Math.min(a.right, b.right), top: Math.max(a.top, b.top), bottom: Math.min(a.bottom, b.bottom) })
  const shows = (b: Box) => wide(b) > SLACK && high(b) > SLACK

  const styles = new Map<Element, CSSStyleDeclaration>()
  const styleOf = (el: Element) => styles.get(el) ?? styles.set(el, getComputedStyle(el)).get(el)!
  const boxes = new Map<Element, Box>()
  const boxOf = (el: Element) => boxes.get(el) ?? boxes.set(el, el.getBoundingClientRect()).get(el)!
  const placed = (el: Element) => /absolute|fixed|sticky/.test(styleOf(el).position)
  const alpha = (color: string) => { const part = /^rgba\(.*,\s*([\d.]+)\)$/.exec(color) ?? /\/\s*([\d.]+)\)$/.exec(color); return part ? Number(part[1]) : color === 'transparent' ? 0 : 1 }
  /** Whether a box can be seen: a fill, a line all around or a shadow of its own. */
  const painted = (el: Element) => {
    const s = styleOf(el)
    const lined = (side: string) => parseFloat(s.getPropertyValue(`border-${side}-width`)) > 0 && alpha(s.getPropertyValue(`border-${side}-color`)) > 0.02
    return alpha(s.backgroundColor) > 0.02 || s.boxShadow !== 'none' || ['top', 'right', 'bottom', 'left'].every(lined)
  }
  /** Whether nothing under it shows through. */
  const solid = (el: Element) => alpha(styleOf(el).backgroundColor) > 0.6 || styleOf(el).backgroundImage !== 'none' || styleOf(el).backdropFilter !== 'none'
  /** What cuts its content and lets it be moved: a scroller, and the canvas that is dragged. */
  const moves = (el: Element, overflow: string) => /auto|scroll/.test(overflow) || el.matches('.workflow-viewport')
  /** Whether an "…" stands for the lines after its last one (the classes `truncate` and `line-clamp`). */
  const ends = (el: Element) => styleOf(el).webkitLineClamp !== 'none'
  /** Whether that "…" leaves lines of words out. */
  const leavesOut = (el: Element) => el.scrollHeight - el.clientHeight > parseFloat(styleOf(el).fontSize) / 2

  /** How much smaller or larger than laid out it is drawn: 1, but on the canvas that zooms. */
  const zoomOf = (el: HTMLElement) => el.offsetWidth ? wide(boxOf(el)) / el.offsetWidth : 1

  /** `el` and the boxes around it that hold it, the window's own (the page's body) last: what is placed absolutely isn't
   * cut by the plain boxes it stands in. */
  const holdersOf = (el: Element) => {
    const found: Element[] = []
    let position = 'static'
    for (let holder: Element | null = el; holder; holder = holder === document.body ? null : holder.parentElement) {
      const s = styleOf(holder)
      if (s.display === 'contents') continue
      const contains = s.position !== 'static' || s.transform !== 'none' || s.containerType !== 'normal'
      if (holder !== el && holder !== document.body && (position === 'absolute' && !contains || position === 'fixed' && s.transform === 'none')) continue
      found.push(holder)
      if (s.position === 'absolute' || s.position === 'fixed') position = s.position
      else if (contains || position === 'absolute') position = 'static'
    }
    return found
  }

  const found: { problem: string; at: Piece }[] = []
  const cut: { words: string; at: Piece }[] = []
  const pieces: Piece[] = []
  const outside: string[] = []
  const short = (text: string) => { const line = text.replace(/\s+/g, ' ').trim(); return line.length > 48 ? `${line.slice(0, 45)}…` : line }
  const name = (el: Element) => `<${el.tagName.toLowerCase()}${el.getAttribute('class') ? ` class="${el.getAttribute('class')}"` : ''}>`

  /** Notes a piece as it shows, and what cuts it or doesn't hold it. */
  const add = (el: Element, what: string, kind: Piece['kind'], full: Box) => {
    const piece: Piece = { el, what, kind, box: full }
    const says = (problem: string) => void found.push({ problem: `${what} ${problem}`, at: piece })
    const holders = holdersOf(el)
    let ended = false
    for (const holder of holders) {
      const { overflowX, overflowY, flexDirection } = styleOf(holder)
      if (overflowX === 'visible' && overflowY === 'visible') continue
      const { box } = piece
      const hold = boxOf(holder)
      // A list that starts at its end (`column-reverse`) scrolls the other way.
      const above = hold.top - full.top - holder.scrollTop
      if (/auto|scroll/.test(overflowY) && flexDirection !== 'column-reverse' && above > high(full) * FREE_LINE + SLACK) {
        found.push({ problem: `${what} starts ${above.toFixed(1)} above ${name(holder)}, where no scrolling reaches`, at: { el: holder, what, kind, box: hold } })
      }
      const cut = both(box, {
        left: overflowX === 'visible' ? -Infinity : hold.left, right: overflowX === 'visible' ? Infinity : hold.right,
        top: overflowY === 'visible' ? -Infinity : hold.top, bottom: overflowY === 'visible' ? Infinity : hold.bottom,
      })
      ended ||= ends(holder)
      // The line after the "…" is hidden by the box's own edge, so space under its text shows the top of that line.
      const under = hold.bottom - parseFloat(styleOf(holder).paddingBottom)
      if (ends(holder) && box.top >= under - SLACK && box.top + high(box) * FREE_LINE < hold.bottom - SLACK) says(`shows under its "…" in ${name(holder)}`)
      // Hidden whole is a choice (the chevron before a hover); a part of it is not.
      if (shows(box) && shows(cut)) {
        if (wide(cut) < wide(box) - SLACK && !moves(holder, overflowX)) says(`is cut off by ${(wide(box) - wide(cut)).toFixed(1)} in ${name(holder)}`)
        if (high(cut) < high(box) * (1 - FREE_LINE) - SLACK && !ended && !moves(holder, overflowY)) says(`is cut off by ${(high(box) - high(cut)).toFixed(1)} from below or above in ${name(holder)}`)
      }
      if (holder === document.body && shows(box) && !shows(cut)) outside.push(what)
      piece.box = cut
    }
    const { box } = piece
    if (!shows(box)) return
    pieces.push(piece)
    for (const holder of holders) {
      if (holder === root && root !== document.body || painted(holder) && (holder !== el || kind === 'text')) {
        const hold = boxOf(holder)
        const across = Math.max(hold.left - box.left, box.right - hold.right)
        const down = Math.max(hold.top - box.top, box.bottom - hold.bottom)
        const free = kind === 'picture' ? Math.max(wide(box) * FREE_ICON, SLACK) : SLACK
        if (across > free) return says(`sticks out of ${name(holder)} by ${across.toFixed(1)}`)
        if (down > (kind === 'text' ? high(full) * FREE_LINE : free)) return says(`sticks out of ${name(holder)} by ${down.toFixed(1)}, above or below`)
      }
      // What is placed (a menu over its field, a tag on a card's edge) may leave the box it was placed from.
      if (placed(holder)) return
    }
  }

  /** A text that hides whole where not even a word of it has room (`truncate="first"`, styles/theme.css). */
  const gaveWay = (el: Element) => { const first = el.closest('.truncate-first'); return first !== null && wide(boxOf(first)) < parseFloat(styleOf(first).fontSize) * 3 - 1.5 }
  /** Only read out: it, or a box around it, is cut to a single pixel. */
  const readOut = (el: Element) => holdersOf(el).some((holder) => styleOf(holder).overflowX !== 'visible' && wide(boxOf(holder)) <= 1 && high(boxOf(holder)) <= 1)
  const seen = (el: Element) => el.checkVisibility({ opacityProperty: true, visibilityProperty: true, contentVisibilityAuto: true }) && !gaveWay(el) && !readOut(el)
  const texts = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
  for (let node = texts.nextNode(); node; node = texts.nextNode()) {
    const el = node.parentElement
    if (!node.textContent?.trim() || !el || el.closest('style, script, .xterm') || !seen(el)) continue
    const range = document.createRange()
    range.selectNodeContents(node)
    // Where spaces are kept, the one at a line's end hangs over it, a box of its own that shows nothing.
    const kept = styleOf(el).whiteSpace === 'pre-wrap'
    const lines = [...range.getClientRects()].filter((line, _, all) => !(kept && all.some((words) => words.top === line.top && Math.abs(words.right - line.left) < 0.1)))
    const what = `"${short(node.textContent)}"`
    for (const line of lines) add(el, what, 'text', line)
    const ending = holdersOf(el).find(ends)
    const widest = Math.max(0, ...lines.map(wide)) / zoomOf(el)
    if (!ending && new Set(lines.map((line) => Math.round(line.top))).size >= COLUMN_LINES && widest < parseFloat(styleOf(el).fontSize) * COLUMN_WIDTH && !styleOf(el).whiteSpace.startsWith('pre')) {
      found.push({ problem: `${what} runs down a column ${widest.toFixed(1)} wide`, at: { el, what, kind: 'text', box: lines[0]! } })
    }
    if (ending && leavesOut(ending)) {
      cut.push({ words: ending.textContent!.replace(/\s+/g, ' ').trim(), at: { el, what, kind: 'text', box: boxOf(ending) } })
    }
    const room = ending ? wide(boxOf(ending)) : Infinity
    if (room < parseFloat(styleOf(el).fontSize) * 1.2 && lines.reduce((sum, line) => sum + wide(line), 0) > room + SLACK) {
      found.push({ problem: `${what} has no room but for its "…", ${room.toFixed(1)} wide`, at: { el: ending!.parentElement!, what, kind: 'text', box: boxOf(ending!.parentElement!) } })
    }
  }
  for (const el of root.querySelectorAll('div, ul, pre, section')) {
    if (!/auto|scroll/.test(styleOf(el).overflowY) || el.scrollHeight - el.clientHeight <= 1 || el.clientHeight >= parseFloat(styleOf(el).fontSize) * SCROLL_HEIGHT || !seen(el) || !shows(boxOf(el))) continue
    const what = `the scrolling ${name(el)}`
    found.push({ problem: `${what} shows only ${el.clientHeight} of its ${el.scrollHeight}`, at: { el, what, kind: 'text', box: boxOf(el) } })
  }
  // The words in a field (its hint, or what it holds) are no text of the page's: their one line ends as the field's does.
  const ruler = document.createElement('canvas').getContext('2d')!
  for (const el of root.querySelectorAll<HTMLInputElement>('input:not([aria-hidden="true"])')) {
    const words = el.type === 'password' ? el.placeholder : el.value || el.placeholder
    if (!seen(el) || !shows(boxOf(el)) || /checkbox|radio|range|file/.test(el.type)) continue
    const s = styleOf(el)
    ruler.font = s.font
    const room = el.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight)
    const over = ruler.measureText(words).width - room
    if (over <= SLACK) continue
    const what = `"${short(words)}"`
    const at: Piece = { el, what, kind: 'text', box: boxOf(el) }
    if (s.textOverflow !== 'ellipsis') found.push({ problem: `${what} is cut off by ${over.toFixed(1)} in its field`, at })
    else if (room < parseFloat(s.fontSize) * 1.2) found.push({ problem: `${what} has no room but for its "…", ${room.toFixed(1)} wide`, at })
  }
  const label = (el: Element) => el.closest('[aria-label]')?.getAttribute('aria-label') ?? el.getAttribute('data-symbol') ?? name(el)
  // A button of an icon alone counts whole, and one with a fill or a line: that is where a click lands.
  for (const el of root.querySelectorAll<HTMLElement>('button, svg, img, canvas, [data-symbol]')) {
    if (!seen(el) || el.textContent?.trim() && !(el.matches('button') && painted(el))) continue
    const button = el.matches('button')
    const what = `the ${button ? 'button' : 'icon'} ${label(el)}`
    add(el, what, button ? 'button' : 'picture', boxOf(el))
    const given = el.style.width?.endsWith('px') ? parseFloat(el.style.width) : 0
    const now = wide(boxOf(el)) / zoomOf(el)
    if (now < given - SLACK) found.push({ problem: `${what} is squeezed from ${given} to ${now.toFixed(1)}`, at: { el, what, kind: 'picture', box: boxOf(el) } })
  }

  // Everything answers where it is drawn, whatever it lets clicks through to.
  const all = document.head.appendChild(document.createElement('style'))
  all.textContent = '* { pointer-events: auto !important }'
  /** Whether a piece shows at a point: not under a layer placed over it (a sheet, a menu, a page's header). The point
   * is outside `el` where its text runs out of it (pressed down to no width at all): what is around it answers then. A
   * button answers for itself: the corners it rounds off are no part of it. */
  const seenAt = ({ el, kind }: Piece, x: number, y: number) => {
    const stack = document.elementsFromPoint(x, y)
    const at = stack.findIndex((hit) => hit === el || el.contains(hit) || kind !== 'button' && hit.contains(el))
    return at >= 0 && !stack.slice(0, at).some((hit) => {
      if (!solid(hit)) return false
      for (let over: Element | null = hit; over && !over.contains(el); over = over.parentElement) if (placed(over)) return true
      return false
    })
  }
  const middle = (b: Box) => [(b.left + b.right) / 2, (b.top + b.bottom) / 2] as const
  const problems = new Set(found.filter(({ at }) => seenAt(at, ...middle(at.box))).map(({ problem }) => problem))
  const letters = ({ kind, box: { left, right, top, bottom } }: Piece): Box => {
    const free = kind === 'text' ? (bottom - top) * FREE_LINE : 0
    return { left, right, top: top + free, bottom: bottom - free }
  }
  const down = pieces.map((piece) => ({ piece, box: letters(piece) })).sort((a, b) => a.box.top - b.box.top)
  for (const [i, a] of down.entries()) for (let j = i + 1; j < down.length && down[j]!.box.top < a.box.bottom; j++) {
    const b = down[j]!
    // A group's faces are stacked on purpose, and an icon lies in its button.
    if (a.piece.kind === 'picture' && b.piece.kind === 'picture' || a.piece.el.contains(b.piece.el) || b.piece.el.contains(a.piece.el)) continue
    const over = both(a.box, b.box)
    if (shows(over) && [a, b].every(({ piece }) => seenAt(piece, ...middle(over)))) problems.add(`${a.piece.what} lies over ${b.piece.what} by ${wide(over).toFixed(1)}`)
  }
  const leftOut = new Set(cut.filter(({ at }) => seenAt(at, ...middle(at.box))).map(({ words }) => words))
  all.remove()
  return { problems: [...problems, ...outside.map((what) => `${what} is out of the window, where no scrolling reaches`)], cut: [...leftOut] }
}
