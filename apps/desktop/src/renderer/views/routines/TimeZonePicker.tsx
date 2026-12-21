import { menuRowStyle, scheduleInputStyle } from '../../styles/shared'
import { FilterList, Result, Results } from '../../components/FilterList'
import { Action } from '../../components/Primitives'
import { useMemo, useRef, useState } from 'react'
import { SearchField } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { AnchoredPanel } from '../../components/Menu'
import { Text } from '../../components/Text'
import { currentZone, matchZones, timeZoneOptions, zoneLabel, zoneOffset } from './time-zones'
import { useTr } from '../../lib/use-language'
import './routines.css'

/** The routine's time zone: a button that opens every zone, filtered as you type. */
export function TimeZonePicker({ zone: saved, onChange }: { zone: string; onChange: (zone: string) => void }) {
  const tr = useTr()
  const zone = currentZone(saved)
  const anchor = useRef<HTMLButtonElement>(null)
  const [open, setOpen] = useState(false)
  return (
    <>
      <Action
        ref={anchor}
        className={`${scheduleInputStyle} zone-button tw:flex tw:items-center tw:gap-2 tw:w-60 tw:max-w-full tw:text-left tw:[transition:background-color_var(--hover)] tw:hover:[background:rgba(var(--text-rgb),_0.11)]`}
        aria-label={tr('Time zone, {zone}').replaceAll('{zone}', () => zone)}
        aria-haspopup="listbox"
        aria-expanded={open}
        onClick={() => setOpen(true)}
      >
        <Text truncate grow>{zoneLabel(zone)}</Text>
        <Text tone="secondary">{zoneOffset(zone)}</Text>
        <Icon name="chevron.up.chevron.down" size={10} weight="semibold" color="var(--secondary)" />
      </Action>
      <AnchoredPanel open={open} onClose={() => setOpen(false)} anchor={anchor}>
        <ZoneList
          zone={zone}
          pick={(picked) => {
            setOpen(false)
            onChange(picked)
          }}
        />
      </AnchoredPanel>
    </>
  )
}

/** The search box over the matching zones; ↑/↓ move, Return picks. */
function ZoneList({ zone, pick }: { zone: string; pick: (zone: string) => void }) {
  const tr = useTr()
  const zones = useMemo(() => timeZoneOptions(), [])
  const [query, setQuery] = useState('')
  const matches = useMemo(() => matchZones(zones, query), [zones, query])
  return (
    <FilterList query={query} onQuery={setQuery} selected={zone} onPick={pick} loop={false}>
      <div className="zone-picker tw:w-75 tw:p-2 tw:flex tw:flex-col tw:gap-1.5 tw:[font-size:var(--text-callout)] tw:[&_.search-field]:bg-field tw:[&_.search-field:focus-within]:outline-none">
        <SearchField filter value={query} prompt="Search time zones" onChange={setQuery} />
        <Results className="zone-list tw:max-h-70 tw:overflow-y-auto tw:flex tw:flex-col tw:gap-0.5" aria-label={tr('Time zones')}>
          {matches.map((z, i) => (
            <Result
              key={z.id}
              data-index={i}
              value={z.id}
              className={`${menuRowStyle} `}
            >
              <Text truncate grow>{zoneLabel(z.id)}</Text>
              <Text size="caption" tone="secondary">{z.offset}</Text>
              <span className={`check-slot tw:flex tw:opacity-0 tw:[&.on]:opacity-100 ${z.id === zone ? ' on' : ''}`}>
                <Icon name="checkmark" size={10} weight="semibold" />
              </span>
            </Result>
          ))}
          {matches.length === 0 ? <Text size="callout" tone="secondary" className="zone-empty tw:p-2.5">{tr('No time zone matches “{query}”.').replaceAll('{query}', () => query)}</Text> : null}
        </Results>
      </div>
    </FilterList>
  )
}
