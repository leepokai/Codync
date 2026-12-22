import { useLayoutEffect, useRef, type PointerEvent } from 'react'
import type { PanelPane } from '@shared/panel-layout'
import { useDragOrder, type DragOrderHandlers } from '../../lib/drag-order'
import { pointerDrag } from '../../lib/pointer-drag'
import { analytics } from '../../store/analytics'

function track(action: 'reorder' | 'pan', changed: boolean, cancelled = false) {
  analytics.track({ event: 'panel_tabs_dragged', action, outcome: cancelled ? 'cancelled' : changed ? 'changed' : 'unchanged' })
}

function pan(row: HTMLElement) {
  const left = row.scrollLeft
  let start = 0
  return pointerDrag({
    start: ({ x }) => { start = x },
    over: ({ x }) => { row.scrollLeft = left + start - x },
    drop: () => track('pan', row.scrollLeft !== left),
    cancel: () => { row.scrollLeft = left; track('pan', false, true) },
  })
}

/** Recheck the tab under a stationary pointer as the strip scrolls past it. */
function sort(row: HTMLElement, move: DragOrderHandlers) {
  let frame = 0
  const hover = (x: number) => {
    cancelAnimationFrame(frame)
    if (!row.isConnected) return
    const rect = row.getBoundingClientRect()
    const edge = Math.min(28, rect.width / 4)
    const left = row.scrollLeft
    if (x < rect.left + edge) row.scrollLeft -= 8
    else if (x > rect.right - edge) row.scrollLeft += 8
    if (left !== row.scrollLeft) frame = requestAnimationFrame(() => hover(x))

    const hit = Math.max(rect.left + 1, Math.min(x, rect.right - 1))
    const tab = document.elementFromPoint(hit, rect.top + rect.height / 2)?.closest<HTMLElement>('[data-panel-tab]')
    if (!tab?.dataset.panelTab || tab.parentElement !== row) return
    const box = tab.getBoundingClientRect()
    move.over(tab.dataset.panelTab, x, { top: box.left, height: box.width })
  }
  return pointerDrag({
    start: move.lift,
    over: ({ x }) => hover(x),
    drop: () => { cancelAnimationFrame(frame); move.drop() },
    cancel: () => { cancelAnimationFrame(frame); move.cancel(); track('reorder', false, true) },
  })
}

export function usePanelTabs(pane: PanelPane, reorder: (next: PanelPane) => void) {
  const bar = useRef<HTMLDivElement>(null)
  const { order, held, handlers } = useDragOrder((tabs) => {
    if (!bar.current || tabs.length !== pane.tabs.length || !tabs.every((id) => pane.tabs.includes(id))) {
      track('reorder', false, true)
      return
    }
    reorder({ ...pane, tabs })
    track('reorder', true)
  })
  const tabs = order ?? pane.tabs
  const active = tabs.indexOf(pane.shown ?? '')
  useLayoutEffect(() => {
    const row = bar.current?.querySelector<HTMLElement>('.panel-tabs-row')
    if (!row || held || active < 0) return
    // By hand: `scrollIntoView` also scrolls the chat view, to reach a panel that still slides in from past its edge.
    const reveal = () => {
      const tab = row.children[active]?.getBoundingClientRect()
      if (!tab) return
      const strip = row.getBoundingClientRect()
      if (tab.left < strip.left) row.scrollLeft += tab.left - strip.left
      else if (tab.right > strip.right) row.scrollLeft += tab.right - strip.right
    }
    reveal()
    const observer = new ResizeObserver(reveal)
    observer.observe(row)
    return () => observer.disconnect()
  }, [active, pane.shown, tabs.length, held])

  const drag = (id: string) => ({
    'data-panel-tab': id,
    'data-held': held === id || undefined,
    onPointerDown(event: PointerEvent<HTMLSpanElement>) {
      const row = event.currentTarget.parentElement
      if (!row || (event.target as Element).closest('.panel-tab-close')) return
      if (event.pointerType === 'touch') return
      if (event.altKey) event.preventDefault()
      const gesture = event.altKey ? pan(row) : sort(row, handlers(tabs, id))
      gesture.onPointerDown(event)
    },
  })
  return { bar, tabs, drag }
}
