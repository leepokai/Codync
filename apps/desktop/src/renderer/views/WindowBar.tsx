import { createContext } from 'react'
import { IconButton } from '../components/Controls'
import { HStack } from '../components/Stack'
import './window-bar.css'

/** Where the page shown puts its part of the window's bar: the conversation's bot (`title`) and panel toggle (`end`).
 * Null while another page covers it. */
type Slots = { title: HTMLElement | null; end: HTMLElement | null }
/** No part of the bar: for a page another covers, or one shown where the window's bar isn't. */
export const NO_BAR_SLOTS: Slots = { title: null, end: null }
export const WindowBarSlots = createContext<Slots>(NO_BAR_SLOTS)

/**
 * The bar across the top of the window, which also moves it: Back and Forward through the places the window has shown
 * (null at either end), the list's toggle on a page that has a list, and at the far end what the conversation puts there.
 */
export function WindowBar({ back, forward, toggleList, setTitle, setEnd }: {
  back: (() => void) | null
  forward: (() => void) | null
  toggleList: (() => void) | null
  setTitle: (slot: HTMLElement | null) => void
  setEnd: (slot: HTMLElement | null) => void
}) {
  return (
    <header className="window-bar tw:absolute tw:[inset:0_0_auto] tw:z-8 tw:h-11.5 tw:flex tw:items-center tw:gap-2.5 tw:[padding:0_10px_0_14px] tw:bg-window-chrome tw:[&_.icon-button:disabled]:opacity-35 tw:[&_.title-pill]:flex-row tw:[&_.title-pill]:gap-2 tw:[&_.title-pill]:max-w-85 tw:[&_.title-pill]:[padding:5px_12px_5px_8px] tw:[&_.title-pill]:bg-background tw:[&_.title-pill]:[box-shadow:none] drag">
      <HStack gap={2} className="no-drag">
        <IconButton title="Back" icon="chevron.left" size={28} disabled={!back} onClick={() => back?.()} />
        <IconButton title="Forward" icon="chevron.right" size={28} disabled={!forward} onClick={() => forward?.()} />
        {toggleList ? <IconButton title="Toggle Sidebar" icon="sidebar.left" size={28} onClick={toggleList} /> : null}
      </HStack>
      <span className="window-bar-space tw:flex-1" />
      <div className="window-bar-title tw:flex tw:items-center tw:gap-1.5 tw:min-w-0 no-drag" ref={setTitle} />
      <div className="window-bar-end tw:flex tw:items-center tw:gap-1.5 tw:min-w-0 no-drag" ref={setEnd} />
    </header>
  )
}
