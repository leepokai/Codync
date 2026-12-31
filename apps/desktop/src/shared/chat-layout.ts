// The chat window's columns at their narrowest: the rail, a page's list and what it shows. chat-window.css and
// nav-rail.css repeat them (.chat-window, .nav-rail, .detail, .page-frame).
export const railWidth = 64
// The chrome strip right of and under the page, closing the frame the bar and rail start.
export const frameInset = 8
export const sidebarMinWidth = 196
export const detailMinWidth = 420
// The window can't go narrower than the three, and that must still fit a 720-point portrait display (#359).
export const chatWindowMinWidth = railWidth + sidebarMinWidth + detailMinWidth + frameInset
// The page's floor: the composer dock sits at its bottom, so a shorter page cuts the composer off.
// chat-window.css repeats it (.chat-window).
export const chatWindowMinHeight = 500

// An entry of the rail and the gap under it. nav-rail.css repeats them (.nav-rail-entry, .nav-rail-pages).
export const railEntryHeight = 40
export const railEntryGap = 4

/** Whether `entries` one under the other need more than the `room` the rail has for its pages. */
export const railOverflows = (entries: number, room: number) => entries * (railEntryHeight + railEntryGap) - railEntryGap > room

/** Whether `entries` leave less than one entry's place empty above the rail's foot: some then stand under More. */
export const railCrowded = (entries: number, room: number) => railOverflows(entries + 1, room)

/** The pairing window's page: a code, how it is used and when it ends. */
export const pairingWindow = { width: 340, height: 420 }

/** A width and height, in the window's points (the page's CSS pixels: the app has no page zoom). */
export type Size = readonly [width: number, height: number]

/**
 * The window size that leaves the page at its floor: the frame, title bar and menu bar (Windows, Linux) come on top
 * of the page, so the window's minimum is the page's plus what `frame` adds around `page` (#476, #1268).
 */
export function frameMinimum(frame: Size, page: Size): Size {
  return [
    chatWindowMinWidth + Math.max(0, Math.ceil(frame[0] - page[0])),
    chatWindowMinHeight + Math.max(0, Math.ceil(frame[1] - page[1])),
  ]
}

/** Whether `page` is below the floor, which cuts the composer (bottom) or the details (right) off. */
export const pageBelowFloor = (page: Size) => page[0] < chatWindowMinWidth || page[1] < chatWindowMinHeight
