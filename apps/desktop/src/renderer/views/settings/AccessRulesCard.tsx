import type { AccessLevel, AccessRow } from '@shared/network'
import { CardSection, ChoicePicker, IconButton } from '../../components/Controls'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { accessGroupTitles, accessRowLine, accessTable, changedRow, isCatchAll, levelLabel, readAccessGroups } from '../../lib/access-rules'
import { useModel } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'
import type { NewRuleFor } from './AccessRuleSheet'

const FOOTERS: Record<string, string> = {
  cloud: "ChatGPT, Claude and other assistants in your Codync account. Codync's cloud can read what they send and read. A bot's own switch adds or removes its row.",
  session: 'Coding agents on this computer without a token. Any program of yours can act as one.',
  app: 'Outside apps with a token (MCP access). Routines and workflows need Allow and their switch.',
}

/**
 * Who may do what on this computer: the access rules for cloud assistants, this computer's sessions and the apps with
 * a token, the first that matches deciding; each network's computers stay in its own card. Saved whole.
 */
export function AccessRulesCard({ store, disabled, add, save }: { store: BotStore; disabled: boolean; add: (kind: NewRuleFor) => void; save: (rows: AccessRow[]) => void }) {
  const tr = useTr()
  useModel(store)
  const groups = readAccessGroups(store.network?.accessRules)
  // Cloud rows above Deny apply only while this computer is in the account: the host refuses them otherwise.
  const fixed = (kind: string) => disabled || (kind === 'cloud' && !store.network?.assistantsAvailable)
  return (
    <>
      {groups
        .filter((g) => accessGroupTitles[g.kind] && (g.kind !== 'app' || g.rows.length > 0))
        .map((g) => (
          <CardSection
            key={g.kind}
            title={accessGroupTitles[g.kind]}
            footer={FOOTERS[g.kind]}
            accessory={g.kind === 'app' || fixed(g.kind) ? null : <IconButton title="Add rule" icon="plus" onClick={() => add(g.kind as NewRuleFor)} />}
          >
            {g.rows.map((row, i) => (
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
        ))}
    </>
  )
}
