import { useEffect, useState } from 'react'
import type { Network, NetworkComputer } from '@shared/network'
import { SESSION_WAKES } from '@shared/limits'
import { Button, CardSection } from '../../components/Controls'
import { Dialog, Sheet } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel, useModels } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'
import { useApp } from '../../store/context'
import { copyOf, network, refreshNetwork } from '../../store/network'
import { NetworkCard, type RulesOf } from './NetworkCard'
import { CloudAssistantsCard } from './CloudAssistantsCard'
import { SessionsCard } from './SessionsCard'
import { LimitRow } from '../bots/Limits'
import { AccessRulesCard } from './AccessRulesCard'
import { AccessRuleSheet } from './AccessRuleSheet'
import { InviteSheet, NetworkSetupSheet, RecoverSheet, RecoveryCodeSheet } from './NetworkSheets'
import { errorText } from './parts'
import { RuleSheet } from './RuleSheet'

/** A sheet or dialog open for one network. */
type Open =
  | { kind: 'create' | 'join' }
  | { kind: 'invite' | 'recover' | 'leave'; net: Network }
  | { kind: 'rule'; of: RulesOf }
  | { kind: 'access' }
  | { kind: 'remove'; net: Network; computer: NetworkComputer }

/**
 * A managed computer's networks of the user's computers (codync-network): one card per
 * network, with who is in it and who may message the bots here, and making or joining another.
 * Empty on hosts without `networkView`. Membership is decided here, at the computer; phones
 * only see it.
 *
 * The computer the app runs on is the master of the ones it manages over SSH: its cards add them
 * and hold their rules, so a network it shares with one shows once, in its card. Their own
 * sections show only the networks it isn't in, and make or join none.
 */
export function NetworkSection({ store, heading }: { store: BotStore; /** The computer's name when the page lists several; else the section's own title. */ heading?: string }) {
  const tr = useTr()
  const app = useApp()
  useModel(store)
  const isLocal = store === app.local
  const master = isLocal ? null : app.local
  const others = isLocal ? app.managedStores.filter((s) => s !== store) : []
  // Cloud computers are added like the ones managed over SSH, but their rules stay theirs (set at that computer).
  const clouds = isLocal ? app.cloudStores : []
  useModel(master)
  useModels(others)
  useModels(clouds)
  const [open, setOpen] = useState<Open | null>(null)
  const [busy, setBusy] = useState(false)
  const view = store.network
  const manageable = store.connection.kind === 'online' && !store.mismatch

  // Opening the page reads it again: the host asks the other computers when what it heard is stale.
  useEffect(() => {
    if (manageable) void refreshNetwork(store)
  }, [store, manageable])

  // A host without networks shows its page empty, with what they are for when it is the only computer.
  if (!view) return heading ? null : <Text size="callout" tone="secondary">{tr('Connect your computers so bots on one can message bots on another.')}</Text>
  const nets = master ? view.networks.filter((net) => !copyOf(net, master)) : view.networks
  // The account's assistants are the same on each of its computers: a managed one shows them only when this one can't.
  const assistants = !master || !master.network?.cloudAssistants?.length ? (view.cloudAssistants ?? []) : []
  if (master && nets.length === 0 && assistants.length === 0) return null

  const run = (work: () => Promise<unknown>) => {
    setBusy(true)
    work()
      .catch((e: unknown) => store.setError(errorText(e)))
      .finally(() => setBusy(false))
  }
  const close = () => setOpen(null)
  const several = view.networks.length > 1
  // The computers this one manages over SSH that are in `net` too, each with its own copy.
  const inside = (net: Network): RulesOf[] => others.flatMap((o) => {
    const theirs = copyOf(net, o)
    return theirs ? [{ store: o, net: theirs }] : []
  })
  const sheetFor = (kind: 'invite' | 'recover') => (open && open.kind === kind ? open.net : null)
  const invite = sheetFor('invite')
  const recover = sheetFor('recover')
  const rule = open?.kind === 'rule' ? open.of : null
  const accessRule = open?.kind === 'access'
  const removing = open?.kind === 'remove' ? open : null
  const leaving = open?.kind === 'leave' ? open.net : null

  return (
    <VStack gap={14}>
      <div className="settings-section-header tw:flex tw:items-center tw:min-h-6 tw:[padding:0_0_10px_2px]">
        <Text as="h3" size="body" weight="semibold" tone="text">{heading ?? tr('Network')}</Text>
      </div>
      {nets.map((net) => (
        <NetworkCard
          key={net.id}
          net={net}
          outside={net.canInvite ? [...others, ...clouds].filter((o) => !copyOf(net, o)) : []}
          rulesOf={[{ store, net }, ...inside(net)]}
          several={several}
          disabled={busy || !manageable}
          act={{
            invite: () => setOpen({ kind: 'invite', net }),
            recover: () => setOpen({ kind: 'recover', net }),
            refresh: () => run(() => network.peers(store)),
            leave: () => setOpen({ kind: 'leave', net }),
            promote: (c) => run(() => network.promote(store, net.id, c.name)),
            remove: (computer) => setOpen({ kind: 'remove', net, computer }),
            add: (other) => run(() => network.add(store, net, other)),
            addRule: (of) => setOpen({ kind: 'rule', of }),
            setRules: (of, rules) => run(() => network.setRules(of.store, of.net, rules)),
            setDefault: (of, level) => run(() => network.setDefaultAccess(of.store, of.net, level)),
          }}
        />
      ))}
      {!master && view.sessions?.length ? <SessionsCard sessions={view.sessions} /> : null}
      {/* The computer's own limit: these sessions belong to no bot, so it isn't in a bot's Limits. */}
      {!master && view.sessionWakes ? (
        <CardSection title="Limits">
          <LimitRow spec={SESSION_WAKES} limit={view.sessionWakes} set={(_, limit) => run(() => network.setSessionWakes(store, limit))} />
        </CardSection>
      ) : null}
      {assistants.length ? (
        <CloudAssistantsCard
          assistants={assistants}
          disabled={busy || store.connection.kind !== 'online'}
          rename={(a, name) => run(() => network.renameAssistant(store, a.clientId, name))}
          forget={(a) => run(() => network.forgetAssistant(store, a.clientId))}
        />
      ) : null}
      {!master && view.accessRules ? (
        <AccessRulesCard
          store={store}
          disabled={busy || !manageable}
          add={() => setOpen({ kind: 'access' })}
          change={(kind, at, level) => run(() => network.setAccessRow(store, kind, at, level))}
          changeLocal={(level) => run(() => network.setLocalAccess(store, level))}
        />
      ) : null}
      {master ? null : (
        <VStack gap={10} className="settings-appear">
          {view.joined ? null : <Text size="callout" tone="secondary">{tr('Connect your computers so bots on one can message bots on another.')}</Text>}
          <HStack gap={8}>
            <Button kind="secondary" disabled={!manageable} onClick={() => setOpen({ kind: 'create' })}>Create network</Button>
            <Button kind="secondary" disabled={!manageable} onClick={() => setOpen({ kind: 'join' })}>Join with invite</Button>
          </HStack>
        </VStack>
      )}

      <Sheet open={open?.kind === 'create' || open?.kind === 'join'} onClose={close}>
        <NetworkSetupSheet key={open?.kind} store={store} joining={open?.kind === 'join'} />
      </Sheet>
      <Sheet open={invite !== null} onClose={close}>
        {invite ? <InviteSheet key={invite.id} store={store} net={invite} /> : null}
      </Sheet>
      <Sheet open={recover !== null} onClose={close}>
        {recover ? <RecoverSheet key={recover.id} store={store} net={recover} /> : null}
      </Sheet>
      <Sheet open={rule !== null} onClose={close}>
        {rule ? <RuleSheet key={`${rule.store.computer.id}/${rule.net.id}`} store={rule.store} net={rule.net} /> : null}
      </Sheet>
      <Sheet open={accessRule} onClose={close}>
        {accessRule ? <AccessRuleSheet store={store} /> : null}
      </Sheet>
      {/* Escape and the dim don't close it: only "I saved it" does. */}
      <Sheet open={store.recoveryCode !== null} onClose={() => {}}>
        {store.recoveryCode ? <RecoveryCodeSheet recovery={store.recoveryCode} done={() => store.setRecoveryCode(null)} /> : null}
      </Sheet>
      <Dialog
        open={removing !== null}
        title={tr('Remove {name} from the network?').replaceAll('{name}', removing?.computer.name ?? '')}
        message={tr("It can't come back with its current key. For a stolen computer, also remove the computers it invited.")}
        actions={
          removing
            ? [
                { title: 'Remove', destructive: true, action: () => run(() => network.remove(store, removing.net.id, removing.computer.name, false)) },
                { title: 'Remove with its invites', destructive: true, action: () => run(() => network.remove(store, removing.net.id, removing.computer.name, true)) },
              ]
            : []
        }
        onClose={close}
      />
      <Dialog
        open={leaving !== null}
        title={tr('Leave {network}?').replaceAll('{network}', leaving?.name ?? '')}
        message={tr('This computer stops being in {network}. The others keep listing it until the owner or an admin removes it there; rejoining needs a new invite.').replaceAll(
          '{network}',
          leaving?.name ?? '',
        )}
        actions={leaving ? [{ title: 'Leave', destructive: true, action: () => run(() => network.leave(store, leaving.id)) }] : []}
        onClose={close}
      />
    </VStack>
  )
}
