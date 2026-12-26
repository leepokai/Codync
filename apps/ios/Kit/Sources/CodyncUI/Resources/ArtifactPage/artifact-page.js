// An artifact's page in its viewer, which it fills from edge to edge: nothing of it is out of reach under what lies over
// its ends (docs/features/artifacts/page-script.md). The one copy all three apps run in the page, before its own code:
// `artifact-viewer-inset.ts` on the desktop, `ArtifactViewerInset.kt` on Android, `ArtifactPage.swift` on the iPhone.
//
// `top` and `bottom` are what is covered there, in CSS pixels: the header, and the message box or the button it folds
// into. The bottom is live, by the message `codync-bottom:<pixels>`.
//
// - The root holds both as padding, so the page's first and last lines scroll clear of them and its background still
//   fills the window. What overflows a root of a fixed height gets the same room from `end`, a box after the content,
//   which stays a window tall until the content is measured again: a shorter page would be scrolled back from its end.
// - What the page pins to its window's top (`position: fixed`, or `sticky` against the page's own scroll, at `top: 0`)
//   goes below the header, and what it pins to the bottom above the box, as far from it as it was from the window. A bar
//   sticky inside a box that scrolls on its own, or fixed inside one that holds its fixed boxes (a transform, a filter,
//   containment), moves with that box. So does an absolutely placed one, unless it is placed from the window: then its
//   edges move too, except one above the top on purpose (a hidden skip link).
// - A `vh`, and a percentage of the window's height, measures what shows between the two, so a page as tall as its window
//   keeps its last row in view. Styles from another origin can't be read, so theirs stay as they are, and so does a value
//   with text or an address in it: the data of a picture or a font written there has a "5vh" in it sooner or later.
//
// What this writes over goes back before each recheck, so a later class, media query or the page's own write takes
// effect; meanwhile transitions are off, or a bar that has one would glide back each time. Checks are batched into one
// frame, and a change to the page rechecks only the nodes it added or changed.
(top, bottom) => {
  const root = document.documentElement
  const sheet = new CSSStyleSheet()
  // The iPhone's header, which WebKit was told of, is off an `lvh` already, but not off a `vh`. An Android WebView may be
  // too old for the unit. The page's own `scroll-padding` wins over the one here, by `:where`.
  const whole = CSS.supports('height', '1lvh') ? '100lvh' : '100vh'
  sheet.replaceSync(`
    html {
      --codync-top: ${top}px;
      --codync-bottom: ${bottom}px;
      --codync-vh: calc((${whole} - var(--codync-top) - var(--codync-bottom)) / 100);
      box-sizing: border-box !important;
      padding-top: var(--codync-top) !important;
      padding-bottom: var(--codync-bottom) !important;
    }
    :where(html) {
      scroll-padding: var(--codync-top) 0 var(--codync-bottom);
    }`)
  const insets = sheet.cssRules[0].style
  const queued = new Set()
  const own = new WeakMap()
  const read = new WeakMap([[sheet, sheet.cssRules.length]])
  const end = document.createElement('div')
  end.style.cssText = 'position:absolute;left:0;width:1px;visibility:hidden;pointer-events:none;transition:none'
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
  const still = (el) => { if (!own.get(el)?.transition) put(el, 'transition', 'none') }

  const ownScroller = (el) => {
    for (let box = el.parentElement; box && box !== document.body && box !== root; box = box.parentElement) {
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

  const shown = (value) => String(value).replace(/([0-9.]+)%/g, 'calc($1 * var(--codync-vh))')
  const units = (style) => {
    if (!/[0-9][dls]?vh/.test(style.cssText)) return
    for (const prop of [...style]) {
      const value = style.getPropertyValue(prop)
      if (/["']|url\(/.test(value)) continue
      const fitted = value.replace(/(?<![a-zA-Z0-9_-])(-?[0-9.]+)[dls]?vh(?![a-z])/g, 'calc($1 * var(--codync-vh))')
      if (fitted !== value) style.setProperty(prop, fitted, style.getPropertyPriority(prop))
    }
  }
  const rules = (list) => {
    for (const rule of list) {
      if (rule.style) units(rule.style)
      if (rule.cssRules) rules(rule.cssRules)
    }
  }
  const sheets = () => {
    for (const sheet of [...document.styleSheets, ...document.adoptedStyleSheets]) {
      let list
      try { list = sheet.cssRules } catch { continue }
      if (read.get(sheet) === list.length) continue
      read.set(sheet, list.length)
      rules(list)
    }
  }

  const plan = (el) => {
    const style = getComputedStyle(el)
    const moves = {}
    if (el === root) {
      // `innerHeight` shrinks in WebKit as someone zooms in; `clientHeight` leaves out a scroll bar.
      const full = Math.max(innerHeight, document.scrollingElement?.clientHeight ?? 0)
      const between = full - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom)
      for (const prop of ['height', 'min-height']) if (Math.abs(parseFloat(style.getPropertyValue(prop)) - between) < 1) moves[prop] = '100%'
    }
    const { position } = style
    if (!/^(fixed|sticky|absolute)$/.test(position)) return moves
    if (position === 'sticky' ? ownScroller(el) : held(el, position === 'absolute')) return moves
    const values = el.computedStyleMap()
    const [top, bottom] = [values.get('top'), values.get('bottom')]
    if (position === 'absolute' ? top.unit === 'px' && top.value >= 0 : top.value === 0) moves.top = `calc(${top} + var(--codync-top))`
    if (bottom.value >= 0) moves.bottom = `calc(${shown(bottom)} + var(--codync-bottom))`
    if (position === 'sticky') return moves
    for (const prop of ['height', 'min-height', 'max-height']) {
      const value = String(values.get(prop))
      if (value.includes('%')) moves[prop] = shown(value)
    }
    return moves
  }

  const extend = () => {
    if (!document.body) return
    const content = document.compatMode === 'CSS1Compat' ? document.body : root
    const padded = content === root && root.scrollHeight <= root.offsetHeight
    const at = padded ? 0 : Math.round(content.getBoundingClientRect().top + scrollY + content.scrollHeight)
    if (!end.isConnected || end.at !== at) {
      root.append(end)
      end.style.top = `${end.at = at}px`
    }
    end.style.height = 'var(--codync-bottom)'
  }

  const check = () => {
    frame = 0
    sheets()
    const els = new Set()
    for (const node of queued) {
      if (!node.isConnected || !node.style) continue
      els.add(node)
      for (const el of node.getElementsByTagName('*')) if (el.style) els.add(el)
    }
    queued.clear()
    els.delete(end)
    for (const el of els) {
      units(el.style)
      const props = Object.keys(own.get(el) ?? {})
      if (props.length) still(el)
      for (const prop of props) restore(el, prop)
    }
    const moves = [...els].map((el) => [el, plan(el)])
    for (const [el, to] of moves) {
      for (const prop in to) {
        still(el)
        put(el, prop, to[prop])
      }
    }
    if (moves.length) root.offsetHeight
    for (const el of els) restore(el, 'transition')
    extend()
    observer.takeRecords()
  }
  const later = () => { frame ||= requestAnimationFrame(check) }
  const queue = (node) => {
    if (node.nodeType !== 1) return
    queued.add(/^(STYLE|LINK)$/.test(node.nodeName) ? root : node)
    later()
  }
  const all = () => queue(root)

  const observer = new MutationObserver((changes) => {
    for (const change of changes) {
      if (change.type === 'attributes' || change.target.nodeName === 'STYLE') queue(change.target)
      else change.addedNodes.forEach(queue)
    }
  })
  observer.observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'style', 'open'] })
  addEventListener('message', (event) => {
    const height = /^codync-bottom:([0-9]+)$/.exec(event.data)?.[1]
    if (!height) return
    event.stopImmediatePropagation()
    end.style.height = '100vh'
    insets.setProperty('--codync-bottom', `${height}px`)
    later()
  })
  addEventListener('scroll', later, { passive: true })
  for (const event of ['resize', 'DOMContentLoaded', 'load']) addEventListener(event, all)

  // Stays among the sheets a page adopts, also when it puts others in their place.
  const adopted = Object.getOwnPropertyDescriptor(Document.prototype, 'adoptedStyleSheets')
  const adopt = (sheets) => {
    adopted.set.call(document, [...new Set([...sheets, sheet])])
    all()
  }
  Object.defineProperty(document, 'adoptedStyleSheets', { get: adopted.get, set: adopt, configurable: true })
  adopt(document.adoptedStyleSheets)
}
