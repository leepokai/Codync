import type { AccessLevel, AccessRow } from '@shared/network'
import { CardSection, ChoicePicker, IconButton } from '../../components/Controls'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { accessRowLine, accessTable, changedRow, isCatchAll, levelLabel, ownGroups, readAccessGroups } from '../../lib/access-rules'
import { useModel } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'

/**
 * Who may do what on this computer: the access rules for cloud assistants, this computer's sessions and the apps with
 * a token, in one card, the first that matches deciding; each network's computers stay in its own card. Saved whole.
 */
export function AccessRulesCard({ store, disabled, add, save }: { store: BotStore; disabled: boolean; add: () => void; save: (rows: AccessRow[]) => void }) {
  const tr = useTr()
  useModel(store)
  const groups = readAccessGroups(store.network?.accessRules)
  // Cloud rows above Deny apply only while this computer is in the account: the host refuses them otherwise.
  const fixed = (kind: string) => disabled || (kind === 'cloud' && !store.network?.assistantsAvailable)
  const rows = groups.filter((g) => ownGroups.includes(g.kind)).flatMap((g) => g.rows.map((row, i) => ({ g, row, i })))
  return (
    <CardSection
      title="Who may do what here"
      footer="The first rule that matches decides: a rule naming one sender or bot comes before the others."
      accessory={disabled ? null : <IconButton title="Add rule" icon="plus" onClick={add} />}
    >
      {rows.map(({ g, row, i }) => (
        <HStack key={`${row.from}→${row.to}`} gap={4} className="settings-row settings-appear">
          <Text grow truncate>{accessRowLine(row, tr)}</Text>
          {fixed(g.kind) ? (
            <Text tone="secondary">{tr(levelLabel(row.access, row))}</Text>
          ) : (
            <ChoicePicker
              selection={row.access}
              options={(row.levels?.length ? row.levels : g.levels).map((l) => ({ id: l, label: levelLabel(l, row) }))}
              onChange={(level: AccessLevel) => save(accessTable(changedRow(groups, g.kind, i, level)))}
            />
          )}
          {isCatchAll(row) || g.kind === 'app' ? null : (
            <IconButton title="Delete rule" icon="trash" disabled={disabled} onClick={() => save(accessTable(changedRow(groups, g.kind, i, null)))} />
          )}
        </HStack>
      ))}
    </CardSection>
  )
}
