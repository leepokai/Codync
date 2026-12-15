package com.codync.android

// The artifact viewer's page under its blurred header (docs/features/artifacts.md, Viewer). Mirrors the desktop's
// apps/desktop/src/shared/artifact-viewer-inset.ts: change both together.

/** A doctype and the space before it: a style put before it would drop the page into quirks mode. */
private val DOCTYPE = Regex("^\\uFEFF?\\s*<!doctype[^>]*>", RegexOption.IGNORE_CASE)

/**
 * What the viewer adds to an artifact's page so it starts [inset] CSS pixels (dp) down, below the header: a top margin on
 * the root (which the page's background fills like the rest of the canvas), and a script that moves what the page pins to
 * the top of its window (`position: fixed`, or `sticky` against the page's own scroll, at `top: 0`) down by the header
 * too. WebKit does the second by itself on the iPhone, where the system bar's height is an obscured inset; Android's
 * WebView has none, so a page's sticky bar would hide behind the header. A bar sticky inside a box that scrolls on its
 * own stays where it is. Checks are batched into one frame, and a change to the page rechecks only what it added or changed.
 */
internal fun viewerInsetMarkup(inset: Int): String =
    "<style>html{margin-top:${inset}px!important;scroll-padding-top:${inset}px}</style><script>" + """(() => {
  const inset = '${inset}px'
  const queued = new Set()
  let frame = 0
  const ownScroller = (el) => {
    for (let box = el.parentElement; box && box !== document.body && box !== document.documentElement; box = box.parentElement) {
      if (!/^(visible|clip)$/.test(getComputedStyle(box).overflowY)) return true
    }
    return false
  }
  const lower = (el) => {
    const style = getComputedStyle(el)
    if (style.top !== '0px') return
    if (style.position === 'fixed' || (style.position === 'sticky' && !ownScroller(el))) el.style.setProperty('top', inset)
  }
  const check = () => {
    frame = 0
    for (const node of queued) {
      if (!node.isConnected) continue
      lower(node)
      for (const el of node.getElementsByTagName('*')) lower(el)
    }
    queued.clear()
  }
  const queue = (node) => {
    if (node.nodeType !== 1) return
    queued.add(node)
    frame ||= requestAnimationFrame(check)
  }
  const all = () => queue(document.documentElement)
  new MutationObserver((changes) => {
    for (const change of changes) {
      if (change.type === 'attributes') queue(change.target)
      else change.addedNodes.forEach(queue)
    }
  }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'style'] })
  addEventListener('resize', all)
  addEventListener('DOMContentLoaded', all)
})()""" + "</script>"

/** The viewer's copy of an artifact's HTML, with [viewerInsetMarkup] after its doctype; what is shared stays as it was. */
internal fun underViewerHeader(html: String, inset: Float): String {
    val doctype = DOCTYPE.find(html)?.value.orEmpty()
    return doctype + viewerInsetMarkup(inset.toInt()) + html.substring(doctype.length)
}
