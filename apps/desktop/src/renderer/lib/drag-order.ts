import { useRef, useState } from 'react'
import { moveInOrder } from './computer-roster'
import { pastMiddle } from './usage-order.ts'

/** How a reorder was made: a row dragged with the pointer, or stepped with the keyboard. */
export type ReorderVia = 'drag' | 'keyboard'

/** A list reordered by dragging its rows past each other's middle (`pointerDrag`) or stepping one a place. `order` is the
 * order to show while a row is held or its new place is on its way to `commit`; null shows the list's own. */
export function useDragOrder(commit: (ids: string[], via: ReorderVia) => Promise<void> | void) {
  const [order, setOrder] = useState<string[] | null>(null)
  const [held, setHeld] = useState<string | null>(null)
  // A drag's handlers are the ones from when it was pressed: they read the order here, not from that render.
  const moving = useRef<string[]>([])
  // A drop saves through the latest `commit`, which knows the list as it is now (it may have changed while held).
  const latest = useRef(commit)
  latest.current = commit
  const save = (next: string[], via: ReorderVia) => {
    setOrder(next)
    // A later move keeps its own order on screen until its own answer.
    void Promise.resolve(latest.current(next, via)).finally(() => setOrder((current) => (current === next ? null : current)))
  }
  /** Row `id`'s handlers, `ids` the order shown now. */
  const handlers = (ids: string[], id: string) => ({
    lift: () => { moving.current = ids; setHeld(id); setOrder(ids) },
    over: (target: string, y: number, box: { top: number; height: number }) => {
      const down = moving.current.indexOf(target) > moving.current.indexOf(id)
      if (!pastMiddle(down, y, box)) return
      moving.current = moveInOrder(moving.current, id, target)
      setOrder(moving.current)
    },
    drop: () => {
      setHeld(null)
      if (moving.current.join() === ids.join()) setOrder(null)
      else save(moving.current, 'drag')
    },
    cancel: () => { setHeld(null); setOrder(null) },
    step: (by: number) => {
      const target = ids[ids.indexOf(id) + by]
      if (target) save(moveInOrder(ids, id, target), 'keyboard')
    },
  })
  return { order, held, handlers }
}

export type DragOrderHandlers = ReturnType<ReturnType<typeof useDragOrder>['handlers']>
