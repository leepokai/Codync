/**
 * A `codync://pair` link as the desktop app saves it.
 *
 * The same link the phones scan (`apps/ios/.../Pairing.swift`, `apps/android/.../Pairing.kt`): a computer's signing
 * key, its addresses and a one-time code. The desktop had no reader, so a link opened here went to connector OAuth
 * (`main/auth.ts`) and was dropped. This keeps what is worth saving — never the code, which lives for ten minutes —
 * and the addresses it can dial.
 */

/** What a saved computer needs; matches `Computer` without the fields the app fills in (colour, device). */
export interface PairedComputer {
  id: string
  name: string
  signKey: string
  urls: string[]
  cloud: string | null
}

export interface PairLink {
  computer: PairedComputer
  /** The one-time code, spent by asking the computer to let this app in. */
  code: string
}

export class PairLinkError extends Error {
  constructor(
    readonly kind: 'notPairingLink' | 'outdatedHost' | 'invalid' | 'noAddress',
    message: string,
  ) {
    super(message)
  }
}

/** The schemes a pairing link can arrive on: the app's own and the bundle id, as `main/auth.ts` registers both. */
const SCHEMES: Record<string, true> = { codync: true, 'codync-dev': true, 'com.pokai.codync': true, 'com.pokai.codync.dev': true }

/** Phones keep at most this many addresses; a computer with many networks sends more, best first. */
export const MAX_PAIR_URLS = 16

const isDirectURL = (value: string) => {
  try {
    const url = new URL(value)
    return (url.protocol === 'http:' || url.protocol === 'https:') && url.host !== ''
  } catch {
    return false
  }
}

/** The addresses worth dialing: valid `http(s)` roots, once each, in the order the computer listed them. */
export function directUrls(raw: string): string[] {
  const seen = new Set<string>()
  const kept: string[] = []
  for (const part of raw.split(',')) {
    const value = part.trim()
    if (!value || !isDirectURL(value)) continue
    const url = new URL(value)
    const root = `${url.protocol}//${url.host}`
    if (seen.has(root)) continue
    seen.add(root)
    kept.push(root)
    if (kept.length === MAX_PAIR_URLS) break
  }
  return kept
}

const isCloud = (value: string) => {
  try {
    const url = new URL(value)
    return url.protocol === 'https:' && url.host !== ''
  } catch {
    return false
  }
}

const base64urlLength = (value: string) => {
  const clean = value.replace(/-/g, '+').replace(/_/g, '/')
  const padding = clean.length % 4 === 0 ? 0 : 4 - (clean.length % 4)
  const bytes = (clean.length + padding) * 3 / 4 - padding
  return Number.isInteger(bytes) && bytes >= 0 ? bytes : -1
}

/**
 * Parses a pairing link. `undefined` when the text isn't a pairing link at all (a connector callback, say);
 * a `PairLinkError` when it is one but can't be used.
 */
export function parsePairLink(text: string): PairLink | undefined {
  let url: URL
  try {
    url = new URL(text.trim())
  } catch {
    return undefined
  }
  const scheme = url.protocol.replace(/:$/, '').toLowerCase()
  if (SCHEMES[scheme] !== true || url.host.toLowerCase() !== 'pair') return undefined

  // A bare `codync://pair` (or one with no query) carries nothing: not a pairing link, not an error to show.
  if (!url.search || url.search === '?') return undefined

  const params = url.searchParams
  const one = (key: string) => {
    const all = params.getAll(key)
    if (all.length > 1) throw new PairLinkError('invalid', 'This pairing link has a field twice. Show a new one on the computer.')
    return all[0] ?? ''
  }

  // The host's `pairing_url` (host/src/service/mod.rs) and both phone apps speak version 4: the signing key, the
  // addresses and the code. No box key since v4; a v3 link names a computer whose messages this app can't read.
  const version = one('v')
  if (version !== '4') throw new PairLinkError('outdatedHost', 'Update Codync on your computer, then show a new pairing code.')

  const id = one('id')
  const signKey = one('sk')
  const code = one('code')
  if (!id || !signKey || !code) throw new PairLinkError('invalid', 'This pairing code is damaged. Show a new one on the computer.')
  if (base64urlLength(signKey) !== 32 || base64urlLength(code) !== 16) {
    throw new PairLinkError('invalid', 'This pairing code is damaged. Show a new one on the computer.')
  }


  const urls = directUrls(one('urls'))
  const cloudRaw = one('cloud')
  const cloud = cloudRaw && isCloud(cloudRaw) ? cloudRaw.replace(/\/$/, '') : null
  if (urls.length === 0 && !cloud) throw new PairLinkError('noAddress', 'This pairing code carries no address to reach the computer.')

  const name = one('name').trim() || 'Remote computer'
  return { computer: { id, name, signKey, urls, cloud }, code }
}

/** Whether a string is a pairing link at all, without validating it (for routing a `codync://` URL). */
export function isPairLink(text: string): boolean {
  try {
    const url = new URL(text.trim())
    return SCHEMES[url.protocol.replace(/:$/, '').toLowerCase()] === true && url.host.toLowerCase() === 'pair'
  } catch {
    return false
  }
}

/** `http://host:port` → `ws(s)://host:port/channel?v=1`, the host's direct channel (`serve_direct`). */
export function channelUrl(address: string): string | null {
  try {
    const url = new URL(address)
    url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:'
    url.pathname = '/channel'
    url.search = 'v=1'
    return url.toString()
  } catch {
    return null
  }
}
