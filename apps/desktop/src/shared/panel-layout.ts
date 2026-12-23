/** One pane of the panel beside a conversation: the views open as its tabs, and the one it shows (null: its chooser). */
export interface PanelPane {
  tabs: string[]
  shown: string | null
}

/** The panel on this device: one pane, or two, the second under the first. */
export type PanelLayout = PanelPane[]

/** Every view of a bot, in the order the chooser lists them, each with the key that opens it there. */
export const PANEL_VIEWS = [
  { id: 'details', label: 'Details', icon: 'checklist', key: 'd' },
  { id: 'computer', label: 'Computer', icon: 'display', key: 'c' },
  { id: 'library', label: 'Library', icon: 'folder', key: 'l' },
  { id: 'memory', label: 'Memory', icon: 'brain', key: 'm' },
  { id: 'settings', label: 'Settings', icon: 'gearshape', key: 's' },
  { id: 'browser', label: 'Browser', icon: 'globe', key: 'b' },
  { id: 'terminal', label: 'Terminal', icon: 'terminal', key: 't' },
] as const

export type PanelView = (typeof PANEL_VIEWS)[number]['id']

/** The views a pane opens a new tab of each time one is picked (several web pages, several shells): `<view>:<id>`. */
export const MULTI_VIEWS = ['browser', 'terminal'] as const satisfies readonly PanelView[]
export type MultiView = (typeof MULTI_VIEWS)[number]
const isMultiView = (view: string): view is MultiView => (MULTI_VIEWS as readonly string[]).includes(view)
/** The view a tab of a multi view is one of ('browser' for `browser:k3x9`), else null. */
export const multiView = (tab: string): MultiView | null => MULTI_VIEWS.find((v) => tab.startsWith(`${v}:`) && tab.length > v.length + 1) ?? null

/** The tabs of multi views among `tabs`, each numbered among its view's (`n`: 2 for "Terminal 2"). */
export function multiTabs(tabs: readonly string[]): { id: string; view: MultiView; n: number }[] {
  const counts = new Map<MultiView, number>()
  return tabs.flatMap((id) => {
    const view = multiView(id)
    if (!view) return []
    const n = (counts.get(view) ?? 0) + 1
    counts.set(view, n)
    return [{ id, view, n }]
  })
}

/** The tab of a task's thread: it opens beside the bot's views, from a row of Details. */
export const threadTab = (taskId: string) => `thread:${taskId}`
export const isThreadTab = (tab: string) => tab.startsWith('thread:')

/** The tab of a plan thread's plan, opened beside that thread's tab by its `v<n>` button or a `Plan saved` row. */
export const planTab = (taskId: string) => `plan:${taskId}`
export const isPlanTab = (tab: string) => tab.startsWith('plan:')

/** The tab of a conversation between the panel's bot and another, opened from its row in the chat. */
export const conversationTab = (id: string) => `conversation:${id}`
export const isConversationTab = (tab: string) => tab.startsWith('conversation:')

/** A tab that belongs to the conversation the panel sits beside (a thread, its plan, a conversation), not to every bot's
 * panel as the views do. */
export const isOwnTab = (tab: string) => isThreadTab(tab) || isPlanTab(tab) || isConversationTab(tab)

/** A new panel: one pane on its chooser, where every view opens from. */
export const DEFAULT_PANEL: PanelLayout = [{ tabs: [], shown: null }]

/** `pane` without `view`: when it was the one shown, `back` takes its place if it is there, else the tab beside it, the
 * chooser with none left. */
function without(pane: PanelPane, view: string, back?: string): PanelPane {
  const at = pane.tabs.indexOf(view)
  if (at < 0) return pane
  const tabs = pane.tabs.filter((t) => t !== view)
  return { tabs, shown: pane.shown === view ? (tabs.find((t) => t === back) ?? tabs[Math.min(at, tabs.length - 1)] ?? null) : pane.shown }
}

/** A new tab of a multi view (`browser:k3x9`). */
export const newMultiTab = (view: MultiView) => `${view}:${crypto.randomUUID().slice(0, 8)}`

/** Shows `view` in pane `at`, as a new tab after its others unless it has one there. A view has one tab: it leaves the
 * other pane. Without `at`: in the pane that has its tab, else the one of `from` (the tab it was opened from, which a new
 * tab goes beside), else the first. A multi view (`MULTI_VIEWS`) always opens a new tab of its own. */
export function showView(layout: PanelLayout, picked: string, at?: number, from?: string): PanelLayout {
  const view = isMultiView(picked) ? newMultiTab(picked) : picked
  const paneOf = (tab?: string) => layout.findIndex((p) => tab !== undefined && p.tabs.includes(tab))
  const has = paneOf(view)
  const target = at ?? Math.max(has >= 0 ? has : paneOf(from), 0)
  return layout.map((pane, i) => {
    if (i !== target) return without(pane, view)
    if (pane.tabs.includes(view)) return { ...pane, shown: view }
    const beside = from === undefined ? -1 : pane.tabs.indexOf(from)
    return { tabs: pane.tabs.toSpliced(beside < 0 ? pane.tabs.length : beside + 1, 0, view), shown: view }
  })
}

/** Closes `view`'s tab in pane `at`, going back to `back` when that is still there. */
export const closeView = (layout: PanelLayout, at: number, view: string, back?: string): PanelLayout => layout.map((pane, i) => (i === at ? without(pane, view, back) : pane))

/** The views every bot's panel shares (`shared`) with one conversation's own tabs (`own`, that panel as it was left) in
 * their places: each after the tab it followed there, and shown when it was. */
export function withOwnTabs(shared: PanelLayout, own: PanelLayout): PanelLayout {
  return shared.map((pane, i) => {
    // Joined since: the last pane holds the tabs of both.
    const mine = i < shared.length - 1 ? own.slice(i, i + 1) : own.slice(i)
    const tabs = [...pane.tabs]
    for (const [n, was] of mine.entries()) {
      was.tabs.forEach((tab, at) => {
        if (!isOwnTab(tab) || tabs.includes(tab)) return
        const before = was.tabs[at - 1]
        const beside = before === undefined ? -1 : tabs.indexOf(before)
        // First of its pane it stays first; the tab it followed gone, or its pane joined, it goes last.
        tabs.splice(beside >= 0 ? beside + 1 : at === 0 && n === 0 ? 0 : tabs.length, 0, tab)
      })
    }
    return { tabs, shown: mine.map((p) => p.shown).find((t) => t !== null && isOwnTab(t)) ?? pane.shown }
  })
}

/** `layout` as every bot's panel shares it: without the conversation's own tabs, a pane that shows one keeping the view
 * it `was` on. */
export const sharedViews = (layout: PanelLayout, was: PanelLayout): PanelLayout => layout.map((pane, i) => {
  const tabs = pane.tabs.filter((t) => !isOwnTab(t))
  const shown = pane.shown !== null && isOwnTab(pane.shown) ? (tabs.find((t) => t === was[i]?.shown) ?? tabs[0] ?? null) : pane.shown
  return { tabs, shown }
})

/** Which tab each one was opened from. */
export type Openers = Record<string, string>

/** `tab` opened from `from` (undefined: from the conversation itself). */
export function opened(openers: Openers, tab: string, from?: string): Openers {
  const { [tab]: _, ...rest } = openers
  return from === undefined || from === tab ? rest : { ...rest, [tab]: from }
}

/** `tab` closed: what was opened from it goes back to where it came from itself. */
export function closed(openers: Openers, tab: string): Openers {
  const back = openers[tab]
  return Object.fromEntries(Object.entries(openers).flatMap(([t, from]) => {
    if (t === tab) return []
    if (from !== tab) return [[t, from]]
    return back === undefined || back === t ? [] : [[t, back]]
  }))
}

/** Pane `at` shows its chooser; its tabs stay. */
export const showChooser = (layout: PanelLayout, at: number): PanelLayout => layout.map((pane, i) => (i === at ? { ...pane, shown: null } : pane))

/** One pane becomes two (the new one under it, on its chooser); two become one, holding the tabs of both. */
export function toggleSplit(layout: PanelLayout): PanelLayout {
  const [first, second] = layout
  if (!first) return DEFAULT_PANEL
  if (!second) return [first, { tabs: [], shown: null }]
  return [{ tabs: [...first.tabs, ...second.tabs], shown: first.shown ?? second.shown }]
}

/** The layout as stored, made safe to draw: one or two panes, each tab once and only those it `keeps` (a view this
 * computer has no page for, a thread or plan that is gone or another bot's are left out; a multi view's tab is kept with its
 * view, and the bare view is no tab), a pane showing one of its own tabs or its chooser. A pane whose thread was left
 * out shows its first tab instead. */
export function panelLayout(raw: unknown, keeps: (tab: string) => boolean): PanelLayout {
  const seen = new Set<string>()
  const panes = (Array.isArray(raw) ? raw : []).slice(0, 2).map((pane: Partial<PanelPane> | null): PanelPane => {
    const tabs = (Array.isArray(pane?.tabs) ? pane.tabs : []).filter((t) => typeof t === 'string' && !isMultiView(t) && keeps(multiView(t) ?? t) && !seen.has(t) && !!seen.add(t))
    const gone = typeof pane?.shown === 'string' && isOwnTab(pane.shown)
    return { tabs, shown: tabs.find((t) => t === pane?.shown) ?? (gone ? (tabs[0] ?? null) : null) }
  })
  return panes.length ? panes : panelLayout(DEFAULT_PANEL, keeps)
}

/** The address a typed line previews, or null when it is not a web address: `localhost:3000` and `example.com` get
 * their scheme (plain http for this computer, https for the rest), and only http and https pages show. The app's own
 * page (`own`, its origin) is refused: framed in itself it would hold the app's access. */
export function previewAddress(typed: string, own: string): string | null {
  const text = typed.trim()
  if (!text) return null
  const local = /^(localhost|127\.0\.0\.1|\[::1\])(:|\/|$)/.test(text)
  try {
    const url = new URL(/^[a-z][a-z0-9+.-]*:\/\//i.test(text) ? text : `${local ? 'http' : 'https'}://${text}`)
    return (url.protocol === 'http:' || url.protocol === 'https:') && url.origin !== own ? url.href : null
  } catch {
    return null
  }
}

/** The address a reply's link shows in a Browser tab, or null: only a link written with `http://` or `https://` (a typed
 * address gets a scheme added, a link's `mailto:alice@x.dev` must not become `https://mailto:…`), then what
 * `previewAddress` lets through, so never the app's own page (`own`). */
export const linkPreview = (link: string, own: string) => (/^https?:\/\//i.test(link) ? previewAddress(link, own) : null)
