import type { TextPart } from '@shared/analytics'

/** Whether a text that ends in "…" (`.truncate`, `.line-clamp`: styles/theme.css) is cut: lines of it are left out. */
export const isCut = (text: Element) => text.scrollHeight - text.clientHeight > parseFloat(getComputedStyle(text).fontSize) / 2

const words = (el: Element) => el.textContent!.replace(/\s+/g, ' ').trim()

/** What a field's one line has no room for all of: what was typed (never a password), else its hint. */
function cutWords(field: HTMLInputElement) {
  if (field.value) return field.type !== 'password' && field.scrollWidth > field.clientWidth + 1 ? field.value : null
  const { font, paddingLeft, paddingRight } = getComputedStyle(field)
  const ruler = document.createElement('canvas').getContext('2d')!
  ruler.font = font
  const room = field.clientWidth - parseFloat(paddingLeft) - parseFloat(paddingRight)
  return ruler.measureText(field.placeholder).width > room + 1 ? field.placeholder : null
}

/** What the pointer on `target` should read in a tooltip and no title says yet: the whole of the cut text it is on (under
 * what its own title says: a path, the names behind a count), or the words its button had no room for at all
 * (`truncate="first"` and `"whole"`). */
function untold(target: Element): { on: Element; title: string } | null {
  const text = target.closest('.truncate, .line-clamp')
  const titled = target.closest('[title]')
  const title = titled?.getAttribute('title') ?? ''
  const typed = target instanceof HTMLInputElement ? cutWords(target) : null
  if (typed && !title.includes(typed)) return { on: target, title: typed }
  if (text && isCut(text) && !title.includes(words(text))) return { on: text, title: text === titled && title ? `${title}\n${words(text)}` : words(text) }
  // Hidden whole, a text has less room than a word (3 of its em).
  const gone = [...titled?.querySelectorAll('.truncate-first, .truncate-whole') ?? []]
    .filter((el) => isCut(el) && (el.matches('.truncate-whole') || el.clientWidth < parseFloat(getComputedStyle(el).fontSize) * 3 - 1) && !title.includes(words(el)))
  return gone.length ? { on: titled!, title: [title, ...gone.map(words)].join('\n') } : null
}

/** Whether a line of a text without an "…" of its own runs past `box`, the button or title it stands on. What is only
 * read out doesn't count: it stands in a box a pixel wide (a progress bar's label, a choice's name while it shows its
 * picture alone). */
export function runsOut(box: Element) {
  const { left, right } = box.getBoundingClientRect()
  const range = document.createRange()
  const shown = (el: Element) => {
    for (let at: Element | null = el; at && at !== box; at = at.parentElement) if (at.getBoundingClientRect().width <= 1) return false
    return true
  }
  return [box, ...box.querySelectorAll('*')].filter((el) => !el.closest('.truncate, .line-clamp') && shown(el)).some((el) => [...el.childNodes].some((node) => {
    if (node.nodeType !== Node.TEXT_NODE || !node.textContent?.trim()) return false
    range.selectNodeContents(node)
    return [...range.getClientRects()].some((line) => line.width > 1 && (line.left < left - 1 || line.right > right + 1))
  }))
}

/**
 * Shows what an "…" left out in the system's tooltip while the pointer is on it, whichever view drew it, and says
 * (`onOverflow`) when a text runs past the button or title the pointer comes to.
 */
export function tellCutTexts(onOverflow: (part: TextPart) => void) {
  let told: { on: Element; title: string; before: string | null } | null = null
  const untell = () => {
    // Its view may have given it another title meanwhile: that one stays.
    if (told && told.on.getAttribute('title') === told.title) {
      if (told.before === null) told.on.removeAttribute('title')
      else told.on.setAttribute('title', told.before)
    }
    told = null
  }
  document.addEventListener('pointerout', untell, true)
  document.addEventListener('pointerover', ({ target, relatedTarget }) => {
    if (!(target instanceof Element)) return
    const box = target.closest('.title-pill, button, .chat-notice-error')
    if (box && !box.contains(relatedTarget as Node | null) && runsOut(box)) onOverflow(box.matches('.chat-notice-error') ? 'error_card' : box.matches('.title-pill') ? 'title' : 'button')
    const found = untold(target)
    if (!found) return
    told = { ...found, before: found.on.getAttribute('title') }
    found.on.setAttribute('title', found.title)
  }, true)
}
