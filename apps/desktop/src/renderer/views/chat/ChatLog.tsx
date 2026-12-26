import { Action } from '../../components/Primitives'
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react'
import { Spinner } from '../../components/Controls'
import { usePresence } from '../../components/Overlay'
import { useTr } from '../../lib/use-language'
import { isMine, rowIn, useRowArrivals } from './arrivals'
import type { ChatItem } from './chat-items'
import { earlierPageLostRow, PAGE, rowIndex, startOf } from './chat-pages'
import { MacChatButton } from './MacChatButton'

/** The chat rests on its newest message. */
const atEnd = (el: HTMLElement) => el.scrollHeight - el.scrollTop - el.clientHeight < 8

/** How far down the chat is when `row` starts right under the title. */
const topOf = (el: HTMLElement, row: Element) =>
  el.scrollTop + row.getBoundingClientRect().top - el.getBoundingClientRect().top - parseFloat(getComputedStyle(el).scrollPaddingTop)

/** Whether something in `row` still unfolds or folds away (`.message-fold`, `.reveal`). */
const folds = (row: Element) => row.getAnimations({ subtree: true })
  .some((moving) => moving instanceof CSSTransition && ['max-height', 'grid-template-rows'].includes(moving.transitionProperty))

/**
 * A conversation's rows, a chat's or a thread's: the newest page first and earlier ones as the reader nears the top,
 * brought to the newest as it changes while the reader is at the bottom.
 */
export function ChatLog({ items: all, fresh, canLoadOlder, loadOlder, revealed = null, intro, row, working }: {
  /** Every loaded row, oldest first: a new list only when the conversation changes. */
  items: ChatItem[]
  /** That list as it is now, read after waiting on the computer. */
  fresh: () => ChatItem[]
  /** The computer has rows before the loaded ones. */
  canLoadOlder: boolean
  /** Whether the page brought any rows (the chat's might all be ones it hides, such as routines' run lines). */
  loadOlder: () => Promise<boolean>
  /** A loaded entry to bring into the middle, a new object for each asking. One that can't be found leaves the rows
   *  where they were. */
  revealed?: { entryId: string } | null
  /** In the rows' place while there are none. */
  intro?: ReactNode
  row: (item: ChatItem) => ReactNode
  /** The working line, under the rows. */
  working?: ReactNode
}) {
  const tr = useTr()
  // The newest 40 items first; older pages come in near the top.
  const [firstShown, setFirstShown] = useState<string | null>(null)
  const [loadingEarlier, setLoadingEarlier] = useState(false)
  const start = startOf(all, firstShown)
  const items = all.slice(start)
  const more = start > 0 || canLoadOlder
  // Following the newest message, or reading history: scrolling up releases the bottom,
  // arriving back at the end (or Jump to latest) restores it. Content growth alone never changes it.
  const [following, setFollowingState] = useState(true)
  // Set with the state, not from it: a store change renders before a pending change to it, and would undo it.
  const followingRef = useRef(true)
  const setFollowing = (on: boolean) => {
    followingRef.current = on
    setFollowingState(on)
  }
  const scroller = useRef<HTMLDivElement>(null)
  const lastScrollTop = useRef(0)
  /** The first row as last drawn, and where it was. */
  const firstRow = useRef<{ row: HTMLElement; at: number } | null>(null)
  /** The row the reader opens or closes something in (`data-toggles-row`), its height so far and whether it moves yet;
   *  null once that is done. */
  const toggled = useRef<{ row: HTMLElement; height: number; moves: boolean } | null>(null)
  const last = items[items.length - 1]
  const jump = usePresence(!following && items.length > 0, 200)
  const arrivals = useRowArrivals(items, following)

  const toBottom = (smooth = false) => {
    const el = scroller.current
    if (el) el.scrollTo({ top: el.scrollHeight, behavior: smooth ? 'smooth' : 'auto' })
  }

  // The rows or the room for them changed height: a follower stays at the bottom, and a chat that rests there now has one.
  // What the reader opens is read from its start: it brings the chat down only until its row starts right under the title.
  const keepEnd = () => {
    const el = scroller.current
    if (!el || el.clientHeight === 0) return
    const row = toggled.current
    const height = row?.row.offsetHeight ?? 0
    const start = row && height > row.height ? topOf(el, row.row) : Infinity
    if (row) {
      const moves = folds(row.row)
      // Once it is done, its row grows for other reasons (a narrower window, the text size), and a follower follows on.
      toggled.current = moves || (!row.moves && height === row.height) ? { ...row, height, moves } : null
    }
    if (!followingRef.current) {
      if (atEnd(el)) setFollowing(true)
    } else if (start < el.scrollHeight - el.clientHeight) {
      el.scrollTop = Math.max(el.scrollTop, start)
      setFollowing(false)
    } else toBottom()
  }

  useEffect(() => {
    if (!firstShown && items[0]) setFirstShown(items[0].id)
  }, [firstShown, items])

  // `revealed`: the shown rows reach back to its entry, and it scrolls into the middle, or from its start when it is
  // taller than the room between the title and the message box.
  const [revealing, setRevealing] = useState<{ entryId: string } | null>(null)
  useEffect(() => {
    if (!revealed) return
    const list = fresh()
    const at = list.findIndex((i) => i.kind !== 'separator' && i.entry.id === revealed.entryId)
    if (at < 0) return
    setFirstShown((first) => list[Math.min(at, startOf(list, first))]!.id)
    setRevealing({ entryId: revealed.entryId })
  }, [revealed])
  // At once, not smooth: a smooth scroll still at the end lets the follower take the chat back down. Brought up from
  // the newest, the reader stops following it.
  useEffect(() => {
    const el = scroller.current
    if (!el || !revealing) return
    const row = el.querySelector(`[data-entry-id="${CSS.escape(revealing.entryId)}"]`)
    // What unfolds in it is measured whole: one still growing seems to end the chat, which would then be followed down.
    row?.getAnimations({ subtree: true }).forEach((moving) => { if (moving instanceof CSSTransition) moving.finish() })
    // Where a round begins, it is read from there.
    const round = !!row?.querySelector('.round-divider')
    row?.scrollIntoView({ block: 'center' })
    if (row && (round || topOf(el, row) < el.scrollTop)) row.scrollIntoView({ block: 'start' })
    if (!atEnd(el)) setFollowing(false)
  }, [revealing])

  // A chat too short to scroll pages on its own until it fills the view, as long as each page brings something: one
  // that brought nothing (failed, or a host that has no more) stops it until the reader asks again.
  const filling = useRef(true)
  // Until then the button that asks takes no room, so nothing moves when it leaves; one that failed is the reader's to press.
  const [fits, setFits] = useState(true)
  const showEarlier = async (asked = true) => {
    if (loadingEarlier) return
    if (asked) filling.current = true
    setLoadingEarlier(true)
    let list = all
    let at = start
    if (at === 0) {
      const anchor = list[0]
      if (!(await loadOlder())) {
        filling.current = false
        setFits(false)
      }
      list = fresh()
      const found = anchor ? rowIndex(list, anchor.id) : -1
      if (anchor && found < 0) earlierPageLostRow(anchor.kind)
      at = Math.max(0, found)
    }
    if (at > 0) setFirstShown(list[Math.max(0, at - PAGE)]!.id)
    setLoadingEarlier(false)
  }
  // Only while it's on screen: a chat kept mounted behind another page has no height, and would page its whole history.
  const fill = useRef(() => {})
  fill.current = () => {
    const el = scroller.current
    if (el && el.clientHeight > 0 && more && !loadingEarlier && filling.current && el.scrollHeight - el.clientHeight < 200) void showEarlier(false)
  }
  useEffect(() => fill.current())

  // What goes in or away above the rows (an earlier page, the line that asks for one) keeps the reader's place, wherever
  // they went while it loaded; a follower stays at the bottom.
  useLayoutEffect(() => {
    const el = scroller.current
    if (!el) return
    if (el.clientHeight > 0 && el.scrollHeight > el.clientHeight) setFits(false)
    const was = firstRow.current
    const moved = was?.row.isConnected ? was.row.offsetTop - was.at : 0
    if (followingRef.current) keepEnd()
    else if (moved) el.scrollTop += moved
    const row = el.querySelector<HTMLElement>('[data-entry-id]')
    firstRow.current = row && { row, at: row.offsetTop }
  })

  // A message the user sends brings the chat back to the newest.
  const lastIsMine = last !== undefined && isMine(last)
  useEffect(() => {
    if (lastIsMine) setFollowing(true)
  }, [last?.id, lastIsMine])

  // Rows also change height after layout: images, the text size, what is opened.
  useEffect(() => {
    const el = scroller.current
    if (!el) return
    const observer = new ResizeObserver(() => {
      keepEnd()
      // Shown again, or grown taller: it may not fill the view any more.
      fill.current()
    })
    observer.observe(el.firstElementChild!)
    observer.observe(el)
    return () => observer.disconnect()
  }, [])

  return (
    <div className="transcript-frame">
      <div
        className="transcript"
        ref={scroller}
        role="log"
        data-find-root
        aria-label={tr('Messages')}
        onClickCapture={(e) => {
          const row = (e.target as Element).closest('[data-toggles-row]')?.closest<HTMLElement>('[data-entry-id]')
          if (row) toggled.current = { row, height: row.offsetHeight, moves: false }
        }}
        // Its last step may change no height, which the observer wouldn't tell.
        onTransitionEnd={() => { if (toggled.current) keepEnd() }}
        onScroll={(e) => {
          const el = e.currentTarget
          if (atEnd(el)) setFollowing(true)
          else if (el.scrollTop < lastScrollTop.current - 1) setFollowing(false)
          lastScrollTop.current = el.scrollTop
          if (more && el.scrollTop < 200 && !loadingEarlier) void showEarlier()
        }}
      >
        <div className="transcript-content">
          {more ? (
            <Action className={fits ? 'load-earlier quiet' : 'load-earlier'} disabled={loadingEarlier} onClick={() => void showEarlier()}>
              {loadingEarlier ? <Spinner size={14} /> : tr('Load earlier messages')}
            </Action>
          ) : null}
          {items.length === 0 && intro ? <div className="transcript-intro">{intro}</div> : null}
          {items.map((item) => (
            // `data-entry-id`: what a quote's click looks for (a user row's `item.id` is its nonce).
            <div key={item.id} className={arrivals.has(item.id) ? rowIn(item) : undefined} data-entry-id={item.kind === 'separator' ? undefined : item.entry.id}>
              {row(item)}
            </div>
          ))}
          {working}
          <div className="chat-end" />
        </div>
      </div>
      {jump.mounted ? (
        <div className={`jump-to-latest ${jump.shown ? 'shown' : ''}`} inert={!jump.shown}>
          <MacChatButton
            title="Jump to latest"
            icon="arrow.down"
            direction={[0, 1]}
            onClick={() => {
              setFollowing(true)
              toBottom(true)
            }}
          />
        </div>
      ) : null}
    </div>
  )
}
