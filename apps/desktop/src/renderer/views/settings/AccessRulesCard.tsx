import type { AccessLevel } from '@shared/network'
import { CardSection, ChoicePicker, IconButton } from '../../components/Controls'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ANY, accessRowLine, isCatchAll, levelLabel, ownGroups, ruleApps } from '../../lib/access-rules'
import { useModel } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'

/**
 * Who may do what on this computer: the access rules for cloud assistants, this computer's sessions and the apps with
 * a token, in one card, the first that matches deciding; each network's computers stay in its own card. `change` sets row
 * `at` of group `kind` to a level, or deletes it (`null`).
 */
export function AccessRulesCard({ store, disabled, add, change }: {
  store: BotStore
  disabled: boolean
  add: () => void
  change: (kind: string, at: number, level: AccessLevel | null) => void
}) {
  const tr = useTr()
  useModel(store)
  const groups = store.network?.accessRules ?? []
  // Cloud rows above Deny apply only while this computer is in the account: the host refuses them otherwise.
  const fixed = (kind: string) => disabled || (kind === 'cloud' && !store.network?.assistantsAvailable)
  const rows = groups.filter((g) => ownGroups.includes(g.kind)).flatMap((g) => g.rows.map((row, i) => ({ g, row, i })))
  return (
    <CardSection
      title="Who may do what here"
      footer={[
        tr('The first rule that matches decides: a rule naming one sender or bot comes before the others.'),
        ...(ruleApps(groups).length ? [tr("Between apps without a rule, the sending app's own level applies.")] : []),
      ].join(' ')}
      accessory={disabled ? null : <IconButton title="Add rule" icon="plus" onClick={add} />}
    >
      {rows.map(({ g, row, i }) => (
        <HStack key={`${row.from}→${row.to}`} gap={4} className="settings-row settings-appear">
          <Text grow truncate>
            {accessRowLine(row, tr)}
            {/* Told apart from a bot of the same name. */}
            {row.toKind === 'app' ? <Text size="caption" tone="tertiary"> {tr('App')}</Text> : null}
          </Text>
          {fixed(g.kind) ? (
            <Text tone="secondary">{tr(levelLabel(row.access, row))}</Text>
          ) : (
            <ChoicePicker
              selection={row.access}
              options={(row.levels?.length ? row.levels : g.levels).map((l) => ({ id: l, label: levelLabel(l, row) }))}
              onChange={(level: AccessLevel) => change(g.kind, i, level)}
            />
          )}
          {/* An app's own level (to any bot) stays with the app; only a row naming one bot goes. */}
          {isCatchAll(row) || (g.kind === 'app' && row.to === ANY) ? null : (
            <IconButton title="Delete rule" icon="trash" disabled={disabled} onClick={() => change(g.kind, i, null)} />
          )}
        </HStack>
      ))}
    </CardSection>
  )
}
