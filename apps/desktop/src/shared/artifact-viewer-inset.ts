// The artifact viewer's page under its blurred header (`docs/features/artifacts.md`, Viewer). Android mirrors this file in
// `apps/android/app/src/main/kotlin/com/codync/android/ArtifactViewerInset.kt`: change both together.

/** How tall the viewer's header is (`.artifact-layer` in `library.css`): the artifact runs under it, blurred there. */
const ARTIFACT_HEADER_HEIGHT = 60

/**
 * What the viewer adds to an artifact's page so it starts below the header: a top margin on the root (which the page's
 * background fills like the rest of the canvas), and a script that moves what the page pins to the top of its window
 * (`position: fixed`, or `sticky` against the page's own scroll, at `top: 0`) down by the header too. WebKit does the
 * second by itself on the iPhone, where the system bar's height is an obscured inset; Chromium (the desktop's frame,
 * Android's WebView) has none, so a page's sticky bar would hide behind the header. A bar sticky inside a box that
 * scrolls on its own, or fixed inside one that holds its fixed boxes (a transform, a filter, containment), already moves
 * with the margin and stays where it is. A box placed from the window's top with no positioned ancestor
 * (`position: absolute`) doesn't follow the margin either, so its `top` goes down by the header, unless it sits above the
 * top on purpose (a hidden skip link). A page sized to the window (`html, body { height: 100% }`) shrinks by the header,
 * or its bottom would fall out of the frame. What the script writes over goes back before each recheck, so a later
 * class, media query or the page's own write takes effect. Checks are batched into one frame, and a change to the page
 * rechecks only the nodes it added or changed.
 */
export function viewerInsetMarkup(inset: number): string {
  return `<style>html{margin-top:${inset}px!important;scroll-padding-top:${inset}px}</style><script>(() => {
  const inset = '${inset}px'
  const queued = new Set()
  const own = new WeakMap()
  let frame = 0
  const put = (el, prop, value) => {
    const page = [el.style.getPropertyValue(prop), el.style.getPropertyPriority(prop)]
    el.style.setProperty(prop, value, 'important')
    own.set(el, { ...own.get(el), [prop]: [...page, el.style.getPropertyValue(prop)] })
  }
  const restore = (el, prop) => {
    const saved = own.get(el)?.[prop]
    if (!saved) return
    delete own.get(el)[prop]
    if (el.style.getPropertyValue(prop) === saved[2]) el.style.setProperty(prop, saved[0], saved[1])
  }
  const ownScroller = (el) => {
    for (let box = el.parentElement; box && box !== document.body && box !== document.documentElement; box = box.parentElement) {
      if (!/^(visible|clip)$/.test(getComputedStyle(box).overflowY)) return true
    }
    return false
  }
  const held = (el, absolute) => {
    for (let box = el.parentElement; box; box = box.parentElement) {
      const style = getComputedStyle(box)
      if (absolute && style.position !== 'static') return true
      if (['transform', 'translate', 'rotate', 'scale', 'perspective', 'filter', 'backdropFilter'].some((prop) => style[prop] && style[prop] !== 'none')) return true
      if (/transform|perspective|filter/.test(style.willChange) || /paint|layout|strict|content/.test(style.contain)) return true
      if ((style.containerType || 'normal') !== 'normal' || style.contentVisibility === 'auto') return true
    }
    return false
  }
  const lower = (el) => {
    restore(el, 'top')
    const style = getComputedStyle(el)
    if (style.position === 'absolute') {
      const top = el.computedStyleMap().get('top')
      if (top.unit === 'px' && top.value >= 0 && !held(el, true)) put(el, 'top', 'calc(' + top + ' + ' + inset + ')')
      return
    }
    if (style.top !== '0px') return
    if ((style.position === 'fixed' && !held(el)) || (style.position === 'sticky' && !ownScroller(el))) put(el, 'top', inset)
  }
  const fit = (el) => {
    if (!el) return
    restore(el, 'height')
    if (Math.abs(el.getBoundingClientRect().height - innerHeight) < 1) put(el, 'height', 'calc(100vh - ' + inset + ')')
  }
  const check = () => {
    frame = 0
    if (queued.has(document.documentElement) || queued.has(document.body)) [document.documentElement, document.body].forEach(fit)
    for (const node of queued) {
      if (!node.isConnected) continue
      lower(node)
      for (const el of node.getElementsByTagName('*')) lower(el)
    }
    queued.clear()
    observer.takeRecords()
  }
  const queue = (node) => {
    if (node.nodeType !== 1) return
    queued.add(node)
    frame ||= requestAnimationFrame(check)
  }
  const all = () => queue(document.documentElement)
  const observer = new MutationObserver((changes) => {
    for (const change of changes) {
      if (change.type === 'attributes') queue(change.target)
      else change.addedNodes.forEach(queue)
    }
  })
  observer.observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'style'] })
  addEventListener('resize', all)
  addEventListener('DOMContentLoaded', all)
  addEventListener('load', all)
})()</script>`
}

/**
 * Where the markup goes: after the page's doctype and the comments and space before it (the decoder already dropped a
 * byte order mark), since markup before the doctype would drop the page into quirks mode; at the start without one.
 */
function afterDoctype(text: string): number {
  let at = 0
  for (;;) {
    while (/\s/.test(text.charAt(at))) at += 1
    if (!text.startsWith('<!--', at)) break
    const end = text.indexOf('-->', at + 4)
    if (end < 0) return 0
    at = end + 3
  }
  if (text.slice(at, at + 9).toLowerCase() !== '<!doctype') return 0
  const end = text.indexOf('>', at)
  return end < 0 ? 0 : end + 1
}

/** The viewer's copy of an artifact's HTML, with `viewerInsetMarkup` after its doctype; the file saved or opened in the
    browser stays as it was. */
export function underViewerHeader(html: Uint8Array): Uint8Array {
  const text = new TextDecoder().decode(html)
  const at = afterDoctype(text)
  return new TextEncoder().encode(text.slice(0, at) + viewerInsetMarkup(ARTIFACT_HEADER_HEIGHT) + text.slice(at))
}
