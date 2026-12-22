import { Combobox } from '@base-ui/react/combobox'
import type { ReactNode } from 'react'
import { ScrollPage } from './PageFrame'

/** The host or view already ranks matches. Keep the query independent of the selected id. */
export function FilterList({ children, query, onQuery, selected = null, onPick, loop = true }: {
  children: ReactNode
  query: string
  onQuery: (text: string) => void
  selected?: string | null
  onPick: (id: string) => void
  loop?: boolean
}) {
  return (
    <Combobox.Root<string>
      inline open autoHighlight loopFocus={loop} filter={null}
      value={selected} inputValue={query}
      onInputValueChange={(text, details) => {
        if (details.reason === 'input-change' || details.reason === 'input-clear') onQuery(text)
      }}
      onValueChange={(id) => { if (id !== null) onPick(id) }}
    >
      {children}
    </Combobox.Root>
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
}) {
  return <Combobox.Item nativeButton render={<button />} {...props}>{children}</Combobox.Item>
}
