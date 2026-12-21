import { Combobox } from '@base-ui/react/combobox'
import type { ReactNode } from 'react'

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
export const Results = Combobox.List

export function Result({ children, ...props }: {
  value: string
  children: ReactNode
  className: string
  title?: string
  disabled?: boolean
}) {
  return <Combobox.Item nativeButton render={<button />} {...props}>{children}</Combobox.Item>
}
