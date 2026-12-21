import { useCallback, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react'
import { ResizeHandle } from '../../components/Controls'
import { usePresence } from '../../components/Overlay'
import { useModel } from '../../lib/observable'
import { prefs, usePref } from '../../lib/prefs'
import { useTr } from '../../lib/use-language'
import { useStoreRef } from '../../store/context'
import { SidePanels, type SidePanelState } from '../../store/side-panels'
import { CONVERSATION_MIN, fitPanel, fitsBeside, PANEL_MIN } from './side-panel-width'

/**
 * The panel beside the conversation. The conversation takes its new width at once (one layout,
 * however long the chat), then the panel slides in or out over it; its edge drags the width. The
 * slide moves `right`, not a transform: window drag regions (the panel's top band) follow layout,
 * and a transform would leave them where the slide started, over the corner buttons. `filled`: the panel covers
 * the conversation (which keeps its layout under it) until it is restored.
 */
export function ChatSidePanel({ open, filled, width, max, onResize, children }: {
  open: boolean
  filled: boolean
  width: number
  max: number
  onResize: (width: number) => void
  children: ReactNode
}) {
  const tr = useTr()
  // Animate explicit open/close actions without animating the initial mount.
  const { mounted, shown } = usePresence(open, 300, false)
  const panel = useRef<HTMLDivElement>(null)
  // Nor does what it shows fade in again when it is there from the start (the conversation's panel, left open).
  useLayoutEffect(() => {
    for (const a of panel.current?.getAnimations({ subtree: true }) ?? []) if (a instanceof CSSAnimation && a.animationName === 'fade-in') a.finish()
  }, [])
  const last = useRef({ width, children })
  if (open) last.current = { width, children }
  const content = open ? { width, children } : last.current
  // The content plus the edge's hairline.
  const panelWidth = content.width + 1
  return (
    <>
      <div className="side-panel-slot tw:flex-none" style={{ width: open ? panelWidth : 0 }} />
      {mounted ? (
        <div ref={panel} className="side-panel tw:absolute tw:top-0 tw:bottom-0 tw:z-7 tw:flex tw:justify-end tw:bg-background tw:[transition:right_var(--layout),_width_var(--layout)] tw:overflow-clip tw:[overflow-clip-margin:4px]" inert={!open} style={{ width: filled ? '100%' : panelWidth, right: shown ? 0 : -panelWidth }}>
          {filled ? null : <ResizeHandle label={tr('Resize panel')} width={content.width} min={PANEL_MIN} max={max} edge="leading" onResize={onResize} />}
          <div className="side-panel-content tw:h-full tw:flex-none" style={{ width: filled ? '100%' : content.width }}>{content.children}</div>
        </div>
      ) : null}
    </>
  )
}

/**
 * The panel's width beside the view `view` measures, which keeps `keep` of its width. The width is measured, not
 * rendered: a resize re-renders the view only when what the panel shows changes. Not `beside`: the panel covers the view.
 */
export function useSidePanelWidth(view: RefObject<HTMLElement | null>, keep: number, wanted: number) {
  const room = useRef(1200)
  const want = useRef(wanted)
  want.current = wanted
  const [shown, setShown] = useState('')
  useLayoutEffect(() => {
    const el = view.current
    if (!el) return
    const measure = (width: number) => {
      room.current = width
      setShown(`${fitsBeside(width, keep)} ${fitPanel(want.current, width, keep)}`)
    }
    // Before the first paint, so a panel open from the start never shows at a guessed width.
    measure(el.clientWidth)
    const observer = new ResizeObserver(([e]) => measure(e!.contentRect.width))
    observer.observe(el)
    return () => observer.disconnect()
  }, [view, keep])
  const fit = (w: number) => fitPanel(w, room.current, keep)
  const width = fit(wanted)
  /** The width to keep for a drag to `w`: the one wanted while the panel doesn't move (pushed against a narrow view's
   * limit), so the panel gets it back with the room. */
  const dragged = (w: number) => (fit(w) === width ? wanted : fit(w))
  return { measured: shown !== '', beside: fitsBeside(room.current, keep), width, max: fit(Infinity), dragged }
}

/**
 * The side panel of the conversation `id` in `view` and the artifact over it, as the user left them (`SidePanels`);
 * without `id` they start closed and are forgotten with the view. Coming back to a panel that would cover the
 * conversation for lack of room shows the conversation first: the panel stays away until it is opened again, or the
 * conversation is next shown with room.
 */
export function useSidePanel(view: RefObject<HTMLElement | null>, id: string | null) {
  const store = useStoreRef()
  const [panels] = useState(() => (id === null ? new SidePanels() : store.sidePanels))
  const key = id ?? ''
  const state = useModel(panels).get(key)
  const [wanted, setWanted] = usePref(prefs.detailsPanelWidth)
  const { measured, beside, width, max, dragged } = useSidePanelWidth(view, CONVERSATION_MIN, wanted)
  const [putAway, setPutAway] = useState(false)
  const [artifactKept, setArtifactKept] = useState(state.artifact !== null)
  useLayoutEffect(() => {
    // 0: behind another page, where its room isn't known.
    const room = view.current?.clientWidth ?? 0
    if (room > 0 && panels.get(key).open && !fitsBeside(room, CONVERSATION_MIN)) setPutAway(true)
  }, [])
  const open = state.open && !putAway
  // Maximized, or with no room beside it, the panel fills the window; open, it covers the conversation.
  const filled = state.filled || !beside
  const covered = open && filled
  const change = useCallback((next: Partial<SidePanelState>) => {
    if (next.open !== undefined) setPutAway(false)
    if (next.artifact !== undefined) setArtifactKept(false)
    panels.set(key, next)
  }, [panels, key])
  return {
    ...state, open, change, beside,
    /** The artifact was there when the conversation came back, not opened since. */
    artifactKept,
    /** Opens it over the conversation: a panel that covers that goes back beside it, or closes when there is no room. */
    openArtifact: useCallback((artifact: string) => {
      if (putAway) change({ artifact })
      else change(beside ? { artifact, filled: false } : { artifact, filled: false, open: false })
    }, [change, putAway, beside]),
    closeArtifact: useCallback(() => change({ artifact: null }), [change]),
    toggle: useCallback(() => change({ open: !open }), [change, open]),
    covered,
    /** The conversation can be read: not before the first measure says whether the panel covers it, nor under an artifact. */
    reading: measured && !covered && state.artifact === null,
    setFilled: beside ? (on: boolean) => change({ filled: on }) : undefined,
    /** `ChatSidePanel`'s; null until measured. */
    frame: measured ? { open, filled, width, max, onResize: (w: number) => setWanted(dragged(w)) } : null,
  }
}
