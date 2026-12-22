import { Autocomplete } from '@base-ui/react/autocomplete'
import { Combobox } from '@base-ui/react/combobox'
import type { ReactNode } from 'react'
import { ScrollPage } from './PageFrame'

/** What the user typed, not what a pick or Escape would put in the field. */
const typed = (onQuery: (text: string) => void) => (text: string, details: { reason: string }) => {
  if (details.reason === 'input-change' || details.reason === 'input-clear') onQuery(text)
}

/** The host or view already ranks matches. Keep the query independent of the selected id. */
export function FilterList({ children, query, onQuery, selected, onPick, loop = true }: {
  children: ReactNode
  query: string
  onQuery: (text: string) => void
  selected: string | null
  onPick: (id: string) => void
  loop?: boolean
}) {
  return (
    <Combobox.Root<string>
      inline open autoHighlight loopFocus={loop} filter={null}
      value={selected} inputValue={query} onInputValueChange={typed(onQuery)}
      onValueChange={(id) => { if (id !== null) onPick(id) }}
    >
      {children}
    </Combobox.Root>
  )
}

/** A list to open something from, with nothing selected in it: its first row is highlighted from the start, so Enter
 *  opens it. Each `Result` opens its own with `onClick`. */
export function PaletteList({ children, query, onQuery }: {
  children: ReactNode
  query: string
  onQuery: (text: string) => void
}) {
  return (
    <Autocomplete.Root inline open autoHighlight="always" loopFocus filter={null} value={query} onValueChange={typed(onQuery)}>
      {children}
    </Autocomplete.Root>
  )
}

export const FilterInput = Combobox.Input
/** The matches, which scroll under the field. `className` makes the list the scroller. */
export function Results({ className, ...props }: { className: string; 'aria-label': string; children: ReactNode }) {
  return <Combobox.List render={<ScrollPage className={className} />} {...props} />
}

export function Result({ children, ...props }: {
  value: string
  children: ReactNode
  className: string
  title?: string
  disabled?: boolean
  onClick?: () => void
}) {
  return <Combobox.Item nativeButton render={<button />} {...props}>{children}</Combobox.Item>
}
