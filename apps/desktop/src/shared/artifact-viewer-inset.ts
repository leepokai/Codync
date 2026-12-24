// The artifact viewer's page between its blurred header and the message box over its end: what the page needs for it is
// `artifact-page.js` in the iPhone's Kit, the one script all three apps run in it (`docs/features/artifacts/page-script.md`).

/** How tall the viewer's header is (`.artifact-layer` in `library.css`): the artifact runs under it, blurred there. */
const ARTIFACT_HEADER_HEIGHT = 60

/** What the viewer posts to its page while the message box over it opens, closes or grows. */
export const bottomInsetMessage = (bottom: number) => `codync-bottom:${bottom}`

/** `script` (`artifact-page.js`) for a page of whose ends the viewer covers this many pixels as it loads. */
export const viewerInsetMarkup = (script: string, top: number, bottom: number) => `<script>(${script})(${top}, ${bottom})</script>`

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
    browser stays as it was. `bottom`: how much of its end the viewer covers when it loads. */
export function viewerPage(html: Uint8Array, script: string, bottom: number): Uint8Array {
  const text = new TextDecoder().decode(html)
  const at = afterDoctype(text)
  return new TextEncoder().encode(text.slice(0, at) + viewerInsetMarkup(script, ARTIFACT_HEADER_HEIGHT, bottom) + text.slice(at))
}
