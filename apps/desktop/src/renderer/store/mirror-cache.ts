import type { Bot, Entry } from '@shared/models'

/** Chromium gives one origin about five million UTF-16 code units of localStorage. Mirrors keep at most three,
 * shared between the computers, leaving the app's small records room. */
const MIRROR_CACHE_TOTAL_CHARS = 3_000_000
const MIRROR_CACHE_PREFIX = 'codync-mirror-'
const HOST_ENTRIES_PER_BOT = 200

type MirrorCacheStorage = Pick<Storage, 'getItem' | 'setItem' | 'removeItem' | 'length' | 'key'>

function mirrorKeys(storage: MirrorCacheStorage) {
  const keys: string[] = []
  for (let i = 0; i < storage.length; i++) {
    const key = storage.key(i)
    if (key?.startsWith(MIRROR_CACHE_PREFIX)) keys.push(key)
  }
  return keys
}

function mirrorCount(storage: MirrorCacheStorage, current: string) {
  const keys = mirrorKeys(storage)
  return Math.max(1, keys.length + (keys.includes(current) ? 0 : 1))
}

/** Oversized mirror copies already on the device, including ones whose computer no longer attaches here. */
function boundExistingMirrorCaches(storage: MirrorCacheStorage, current: string) {
  const keys = mirrorKeys(storage).filter((key) => key !== current)
  if (!keys.length) return
  const share = Math.floor(MIRROR_CACHE_TOTAL_CHARS / (keys.length + 1))
  const oversized = keys.map((key) => [key, storage.getItem(key)] as const).filter(([, raw]) => (raw?.length ?? 0) > share)
  for (const [key, raw] of oversized) {
    let cache: unknown
    try {
      cache = JSON.parse(raw!)
    } catch {
      storage.removeItem(key)
      continue
    }
    const record = cache as { bots?: unknown; entries?: unknown }
    if (!record || typeof record !== 'object' || !Array.isArray(record.bots) || !Array.isArray(record.entries)) {
      storage.removeItem(key)
      continue
    }
    try {
      const cachedBots = record.bots as Bot[]
      const cachedEntries = record.entries as Entry[]
      const { entries: _entries, bots: _bots, ...base } = record as { bots: Bot[]; entries: Entry[] }
      const entries = new Map<string, Entry[]>()
      for (const entry of cachedEntries) entries.set(entry.botId, [...(entries.get(entry.botId) ?? []), entry])
      const bots = new Map(cachedBots.map((bot) => [bot.id, bot]))
      const reserved = { ...base, historyBots: historySuperset(base, entries) }
      const baseSize = JSON.stringify({ ...reserved, entries: [] }).length
      const kept = cappedCacheEntries(entries, bots, Math.max(0, share - baseSize))
      storage.setItem(key, JSON.stringify({ ...base, bots: cachedBots, historyBots: exactHistoryBots(base, entries, kept), entries: kept }))
    } catch (error) {
      console.warn('bot cache: could not bound an old copy', error)
    }
  }
}

/** The mirror key sets whose oversized copies were already brought under that set's per-key share. */
const boundedMirrorKeySets = new WeakMap<object, string>()

function pagesHistory(entry: Entry) {
  return !entry.id.startsWith('local-') && entry.seq > 0 && entry.seq !== Number.MAX_SAFE_INTEGER
}

function cacheHistoryBots(cache: Record<string, unknown>) {
  return new Set((Array.isArray(cache.historyBots) ? cache.historyBots : []).filter((id): id is string => typeof id === 'string'))
}

/** Every bot that could need a capped-history mark, reserved in the base size before the exact marks are known. */
function historySuperset(cache: Record<string, unknown>, entries: Map<string, Entry[]>) {
  const all = cacheHistoryBots(cache)
  for (const [id, list] of entries) if (list.some(pagesHistory)) all.add(id)
  return [...all]
}

/** Bots whose pageable host entries were in memory but did not fit the written cache at all. */
function exactHistoryBots(cache: Record<string, unknown>, entries: Map<string, Entry[]>, kept: Entry[]) {
  const exact = cacheHistoryBots(cache)
  for (const [id, list] of entries) {
    if (!list.some(pagesHistory)) continue
    if (kept.some((entry) => entry.botId === id && pagesHistory(entry))) exact.delete(id)
    else exact.add(id)
  }
  return [...exact]
}

function entriesJsonSize(entries: Entry[]) {
  return entries.reduce((size, e) => size + JSON.stringify(e).length, 0) + Math.max(0, entries.length - 1)
}

/**
 * The entries a mirror cache keeps under `budget`, the budget of the serialized array's contents. Each bot keeps a
 * contiguous newest tail, so loading older history never meets a hole inside it. What this device has yet to send is
 * kept even over budget: it may exist nowhere else.
 */
export function cappedCacheEntries(entries: Map<string, Entry[]>, bots: Map<string, Bot>, budget: number): Entry[] {
  const hosted = new Map<string, Entry[]>()
  const failed = new Map<string, Entry[]>()
  const lengths = new Map<Entry, number>()
  const length = (entry: Entry) => {
    let size = lengths.get(entry)
    if (size === undefined) lengths.set(entry, size = JSON.stringify(entry).length)
    return size
  }
  const failedList: Entry[] = []
  for (const [id, list] of entries) {
    const unsent = list.filter((e) => e.id.startsWith('local-') && e.data.status === 'failed')
    failed.set(id, unsent)
    failedList.push(...unsent)
    // Another computer's group stays there: only what this device has yet to send is its own.
    if (!bots.get(id)?.ownedBy) hosted.set(id, list.filter((e) => !e.id.startsWith('local-')).slice(-HOST_ENTRIES_PER_BOT))
  }

  let used = entriesJsonSize(failedList)
  let count = failedList.length
  const next = new Map<string, number>()
  const chosen = new Map<string, Entry[]>()
  for (const id of hosted.keys()) {
    next.set(id, 0)
    chosen.set(id, [])
  }

  // Round by round, every bot gets its newest entry before any gets another, the recently active first when there
  // isn't room for all. A bot whose next entry doesn't fit stops there; skipping it would leave a hole, while smaller
  // entries of the other bots can still use the room.
  const order = [...hosted].sort(([, a], [, b]) => (b[b.length - 1]?.seq ?? 0) - (a[a.length - 1]?.seq ?? 0))
  for (;;) {
    let added = false
    for (const [id, list] of order) {
      const index = next.get(id)!
      if (index >= list.length) continue
      const entry = list[list.length - 1 - index]!
      const cost = length(entry) + (count > 0 ? 1 : 0)
      if (used + cost > budget) {
        next.set(id, list.length)
        continue
      }
      chosen.get(id)!.push(entry)
      next.set(id, index + 1)
      used += cost
      count++
      added = true
    }
    if (!added) break
  }

  const kept: Entry[] = []
  for (const [id] of entries) {
    kept.push(...(chosen.get(id) ?? []).reverse())
    kept.push(...(failed.get(id) ?? []))
  }
  return kept
}

export type MirrorCacheWriteResult = { outcome: 'saved'; historyBots: string[] } | { outcome: 'quota' | 'other' }

/** Writes one computer's mirror cache, smaller when the origin's remaining quota refuses the first size. */
export function writeMirrorCache(
  storage: MirrorCacheStorage,
  key: string,
  cache: Record<string, unknown>,
  entries: Map<string, Entry[]>,
  bots: Map<string, Bot>,
): MirrorCacheWriteResult {
  const keySet = mirrorKeys(storage)
  if (!keySet.includes(key)) keySet.push(key)
  const keyMarker = JSON.stringify(keySet.sort())
  if (boundedMirrorKeySets.get(storage) !== keyMarker) {
    boundedMirrorKeySets.set(storage, keyMarker)
    try {
      boundExistingMirrorCaches(storage, key)
    } catch (error) {
      console.warn('bot cache: could not bound old copies', error)
    }
  }
  const reserved = { ...cache, historyBots: historySuperset(cache, entries) }
  const baseSize = JSON.stringify({ ...reserved, entries: [] }).length
  let budget = Math.max(0, Math.floor(MIRROR_CACHE_TOTAL_CHARS / mirrorCount(storage, key)) - baseSize)
  let failure: unknown
  for (let attempt = 0; attempt < 8; attempt++) {
    const kept = cappedCacheEntries(entries, bots, budget)
    const historyBots = exactHistoryBots(cache, entries, kept)
    const text = JSON.stringify({ ...cache, historyBots, entries: kept })
    try {
      storage.setItem(key, text)
      return { outcome: 'saved', historyBots }
    } catch (error) {
      failure = error
      if (budget === 0) break
      // Halve what was really written, not only the soft cap: a cache already under the cap has to shrink too.
      budget = Math.floor(Math.min(budget, Math.max(0, text.length - baseSize)) / 2)
    }
  }
  console.warn('bot cache: could not save', failure)
  return { outcome: (failure as { name?: string } | null)?.name === 'QuotaExceededError' ? 'quota' : 'other' }
}
