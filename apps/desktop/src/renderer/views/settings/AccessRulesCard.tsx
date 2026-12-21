import { fill } from '@shared/fill'
import type { AccessLevel } from '@shared/network'
import { CardSection, ChoicePicker, IconButton } from '../../components/Controls'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { accessRowLine, canDelete, levelLabel, listedRows, localRow } from '../../lib/access-rules'
import { useModel } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'

/**
 * Who may do what on this computer: the access rules for cloud assistants, this computer's sessions and the apps with
 * a token, then the defaults they come before and this computer's own row, in one card, the first that matches deciding;
 * each network's computers stay in its own card. `change` sets row `at` of group `kind` to a level, or deletes it (`null`).
 */
export function AccessRulesCard({ store, disabled, add, change, changeLocal }: {
  store: BotStore
  disabled: boolean
  add: () => void
  change: (kind: string, at: number, level: AccessLevel | null) => void
  changeLocal: (level: AccessLevel) => void
}) {
  const tr = useTr()
  useModel(store)
  const groups = store.network?.accessRules ?? []
  // Cloud rows above Deny apply only while this computer is in the account: the host refuses them otherwise.
  const fixed = (kind: string) => disabled || (kind === 'cloud' && !store.network?.assistantsAvailable)
  const local = localRow(groups)
  return (
    <CardSection
      title="Who may do what here"
      footer="The first rule that matches decides: a rule naming one sender or bot comes before the others."
      accessory={disabled ? null : <IconButton title="Add rule" icon="plus" onClick={add} />}
    >
      {listedRows(groups).map(({ g, row, i }) => {
        const key = `${row.from}→${row.to}`
        const line = accessRowLine(row, tr)
        const levels = row.levels?.length ? row.levels : g.levels
        const set = (level: AccessLevel) => change(g.kind, i, level)
        if (row.defaultLevel) {
          return <DefaultRow key={key} line={line} access={row.access} defaultLevel={row.defaultLevel} levels={levels} toKind={row.toKind} disabled={fixed(g.kind)} change={set} />
        }
        return (
          <HStack key={key} gap={4} className="settings-row tw:flex tw:items-center tw:gap-2.5 tw:w-full settings-appear">
            <Text grow truncate>
              {line}
              {/* Told apart from a bot of the same name. */}
              {row.toKind === 'app' ? <Text size="caption" tone="tertiary"> {tr('App')}</Text> : null}
            </Text>
            <LevelPicker access={row.access} levels={levels} toKind={row.toKind} disabled={fixed(g.kind)} change={set} />
            {canDelete(row, g) ? <IconButton title="Delete rule" icon="trash" disabled={disabled} onClick={() => change(g.kind, i, null)} /> : null}
          </HStack>
        )
      })}
      {local ? <DefaultRow line={tr('Between your threads and bots')} {...local} disabled={disabled} change={changeLocal} /> : null}
    </CardSection>
  )
}

interface Level {
  access: AccessLevel
  levels: AccessLevel[]
  toKind?: string
  disabled: boolean
  change: (level: AccessLevel) => void
}

/** One of Codync's own defaults: what it covers, the level it comes with, and a button that puts a changed one back. */
export function DefaultRow({ line, detail, defaultLevel, ...level }: Level & { line: string; detail?: string; defaultLevel: AccessLevel }) {
  const tr = useTr()
  const { access, toKind, disabled, change } = level
  const changed = access !== defaultLevel
  const name = tr(levelLabel(defaultLevel, { toKind }))
  return (
    <HStack gap={4} className="settings-row tw:flex tw:items-center tw:gap-2.5 tw:w-full settings-appear">
      <VStack grow className="settings-stack tw:flex tw:flex-col tw:[gap:1px] tw:min-w-0">
        <Text truncate>{line}</Text>
        <Text size="caption" tone="secondary">{changed ? fill(tr('Default: {level}'), { level: name }) : tr('Default')}</Text>
        {detail ? <Text size="caption" tone="tertiary">{tr(detail)}</Text> : null}
      </VStack>
      <LevelPicker {...level} defaultLevel={defaultLevel} />
      {changed && !disabled ? <IconButton title="Restore default" icon="arrow.uturn.backward" onClick={() => change(defaultLevel)} /> : null}
      {/* Its place kept, so the levels line up with the rows that have a button. */}
      {!changed && !disabled ? <span className="access-tail tw:w-7 tw:flex-none" aria-hidden /> : null}
    </HStack>
  )
}

/** A row's level: a menu that marks the default, or words alone where it can't change. */
function LevelPicker({ access, levels, toKind, disabled, change, defaultLevel }: Level & { defaultLevel?: AccessLevel }) {
  const tr = useTr()
  // A mailbox row is told by the levels it can take.
  const label = (l: AccessLevel) => levelLabel(l, { levels, toKind })
  if (disabled) return <Text tone="secondary">{tr(label(access))}</Text>
  return (
    <ChoicePicker
      selection={access}
      options={levels.map((l) => ({ id: l, label: label(l), detail: l === defaultLevel ? 'Default' : undefined }))}
      onChange={change}
    />
  )
}
