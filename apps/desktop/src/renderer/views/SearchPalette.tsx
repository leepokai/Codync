import { FilterInput, FilterList, Result, Results } from '../components/FilterList'
import { useState } from 'react'
import { Icon } from '../components/Icon'
import { Sheet } from '../components/Overlay'
import { VStack } from '../components/Stack'
import { Text } from '../components/Text'
import { useTr } from '../lib/use-language'
import { matchItems, type PaletteItem } from './palette-items'

const isMac = window.codync.platform === 'darwin'
const modifier = isMac ? '⌘' : 'Ctrl+'

/**
 * Grok Bot's search, for the list beside it (bots, threads or workflows): a floating list over the window,
 * arrows/Enter or ⌘1-9 to open one. `label` names the field and `empty` what shows with nothing matching.
 */
export function SearchPalette({ open, items, label, empty, onClose }: { open: boolean; items: PaletteItem[]; label: string; empty: string; onClose: () => void }) {
  return (
    <Sheet open={open} onClose={onClose} width={640} dismissOnDim>
      {open ? <PaletteBody items={items} label={label} empty={empty} onClose={onClose} /> : null}
    </Sheet>
  )
}

function PaletteBody({ items, label, empty, onClose }: { items: PaletteItem[]; label: string; empty: string; onClose: () => void }) {
  const tr = useTr()
  const [query, setQuery] = useState('')
  const results = matchItems(items, query)
  const pick = (item: PaletteItem | undefined) => {
    if (!item) return
    item.pick()
    onClose()
  }

  const onKey = (e: React.KeyboardEvent) => {
    if (e.nativeEvent.isComposing) return
    const digit = Number(e.key)
    if ((isMac ? e.metaKey : e.ctrlKey) && digit >= 1 && digit <= 9) {
      e.preventDefault()
      pick(results[digit - 1])
    }
  }

  return (
    <FilterList query={query} onQuery={setQuery} onPick={(key) => pick(results.find((item) => item.key === key))}>
      <div className="palette tw:flex tw:flex-col tw:[max-height:min(560px,_calc(100vh_-_120px))] tw:bg-surface" onKeyDown={onKey}>
        <div className="palette-field tw:flex tw:items-center tw:gap-2.5 tw:h-14 tw:py-0 tw:px-5 tw:flex-none tw:[font-size:var(--text-title3)] tw:[&_input]:flex-1 tw:[&_input]:min-w-0">
          <Icon name="magnifyingglass" size={15} color="var(--secondary)" />
          <FilterInput autoFocus placeholder={tr('Search')} aria-label={tr(label)} spellCheck={false} />
        </div>
        <Results className="palette-list tw:flex-1 tw:min-h-0 tw:overflow-y-auto tw:[padding:0_8px_8px] tw:flex tw:flex-col tw:gap-0.5" aria-label={tr(label)}>
          {results.map((item, i) => (
            <Result
              key={item.key}
              value={item.key}
              className={`palette-row tw:flex tw:items-center tw:gap-3 tw:w-full tw:min-h-14 tw:py-2 tw:px-3 tw:[border-radius:var(--radius-m)] tw:text-left tw:[transition:background-color_var(--hover)] tw:data-highlighted:[background:var(--bubble-user)]`}
            >
              {item.leading}
              <VStack as="span" gap={2} grow>
                <Text size="body" tone="text" truncate>{item.title}</Text>
                {item.subtitle ? <Text size="subheadline" tone="secondary" truncate>{item.subtitle}</Text> : null}
              </VStack>
              {i < 9 ? <span className="key-cap tw:min-w-4.5 tw:min-h-4.5 tw:grid tw:[place-items:center] tw:[border-radius:var(--radius-xs)] tw:bg-background tw:text-secondary tw:[font-family:var(--mono)] tw:[font-size:var(--text-caption)] palette-key tw:flex-none tw:[font-family:inherit] tw:[font-size:var(--text-callout)] tw:py-0 tw:px-1.5 tw:h-5.5 tw:[border-radius:var(--radius-xs)]">{`${modifier}${i + 1}`}</span> : null}
            </Result>
          ))}
          {results.length === 0 ? <div className="palette-empty tw:py-7 tw:px-0 tw:text-center tw:text-secondary tw:[font-size:var(--text-body)]">{tr(empty)}</div> : null}
        </Results>
      </div>
    </FilterList>
  )
}

