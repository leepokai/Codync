import type { Page } from '@playwright/test'

/**
 * What is wrong with how a title bar (`bar`, a selector) is laid out; nothing when it is right. Every text, icon and
 * button in it is measured where it shows, cut as its boxes cut it: none may lie over another, stick out of a box that
 * holds it (its tab, the bar), or be cut anywhere but in an "…".
 */
export const titleProblems = (page: Page, bar = '.window-bar') => page.locator(bar).filter({ visible: true }).first().evaluate((root) => {
  type Box = { left: number; right: number; top: number; bottom: number }
  type Piece = { el: Element; what: string; picture: boolean; box: Box }
  /** Less than this is rounding, not a sight. */
  const SLACK = 0.5
  const wide = (b: Box) => b.right - b.left
  const both = (a: Box, b: Box): Box => ({ left: Math.max(a.left, b.left), right: Math.min(a.right, b.right), top: Math.max(a.top, b.top), bottom: Math.min(a.bottom, b.bottom) })
  const shows = (b: Box) => wide(b) > SLACK && b.bottom - b.top > SLACK
  const found: string[] = []
  const pieces: Piece[] = []

  const add = (el: Element, what: string, full: Box, picture = false) => {
    let box: Box = { left: full.left, right: full.right, top: full.top, bottom: full.bottom }
    let ellipsis = false
    const holders: Element[] = []
    for (let holder: Element | null = el; holder; holder = holder === root ? null : holder.parentElement) {
      const style = getComputedStyle(holder)
      if (style.display === 'contents') continue
      if (holder !== el || !picture) holders.push(holder)
      if (style.overflowX === 'visible') continue
      const cut = both(box, holder.getBoundingClientRect())
      if (shows(box) && wide(cut) < wide(box) - SLACK) {
        // Hidden whole is a choice (the chevron before a hover); a part of it is not.
        if (shows(cut) && style.textOverflow !== 'ellipsis' && !ellipsis) found.push(`${what} is cut off by ${(wide(box) - wide(cut)).toFixed(1)}`)
        ellipsis ||= style.textOverflow === 'ellipsis'
      }
      box = cut
    }
    if (!shows(box)) return
    for (const holder of holders) {
      const { left, right } = holder.getBoundingClientRect()
      const out = Math.max(left - box.left, box.right - right)
      if (out > SLACK) { found.push(`${what} sticks out of <${holder.tagName.toLowerCase()} class="${holder.className}"> by ${out.toFixed(1)}`); break }
    }
    pieces.push({ el, what, picture, box })
  }

  const texts = document.createTreeWalker(root, NodeFilter.SHOW_TEXT)
  for (let node = texts.nextNode(); node; node = texts.nextNode()) {
    if (!node.textContent?.trim() || !node.parentElement) continue
    const range = document.createRange()
    range.selectNodeContents(node)
    add(node.parentElement, `"${node.textContent}"`, range.getBoundingClientRect())
  }
  // A button of an icon alone counts whole: that is where a click lands.
  for (const el of [...root.querySelectorAll('button, svg, img, canvas')].filter((el) => !el.textContent?.trim())) {
    const picture = !el.matches('button')
    add(el, el.getAttribute('aria-label') ?? el.closest('[aria-label]')?.getAttribute('aria-label') ?? el.tagName.toLowerCase(), el.getBoundingClientRect(), picture)
  }

  for (const [i, a] of pieces.entries()) for (const b of pieces.slice(i + 1)) {
    // A group's faces are stacked on purpose.
    if ((a.picture && b.picture) || a.el.contains(b.el) || b.el.contains(a.el)) continue
    const over = both(a.box, b.box)
    if (shows(over)) found.push(`${a.what} lies over ${b.what} by ${wide(over).toFixed(1)}`)
  }
  return found
})
