import { useEffect, useState } from 'react'
import { fill } from '@shared/fill'
import type { Bot, BotSandbox, SandboxFolder } from '@shared/models'
import { BetaTag, CardSection, ChoiceList, IconButton, SegmentedChoice, Switch } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { Dialog, DialogField, Sheet } from '../../components/Overlay'
import { HStack, IconSlot, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { lastPathComponent } from './drafts'
import { FolderPicker } from './FolderPicker'
import { GroupLabel } from './parts'
import { appIsolation, holdChoices, networkCaption, networkChoices, networkPicks, typedPort, withFolder, withItem, withoutFolder, type Phrase } from './sandbox'

/** Sandbox: what holds the bot and the folders it may change, and whether outside apps' threads on it stay isolated.
 * Each change is saved at once, not with the form. */
export function SandboxSection({ bot, sandbox }: { bot: Bot; sandbox: BotSandbox }) {
  const tr = useTr()
  const store = useStore()
  const online = store.connection.kind === 'online'
  const saving = store.sandboxSaving.has(bot.id)
  // The agent's own settings change without the host: read again as the section opens, and for a new mode or agent.
  useEffect(() => {
    if (online) store.refreshBotSandbox(bot)
    // Not for each new `bot`, which every answer is.
  }, [store, online, bot.id, bot.backend, bot.mode, bot.loginProfile])
  const phrase = ({ text, values }: Phrase) => (values ? fill(tr(text), values) : tr(text))
  return (
    <CardSection title={<HStack gap={6}>{tr('Sandbox')}<BetaTag /></HStack>} fold="bot.sandbox">
      <VStack gap={10}>
        <GroupLabel title="This bot" />
        <ChoiceList
          label="Sandbox"
          selection={sandbox.inEffect}
          options={holdChoices(sandbox, store.backendName(bot.backend)).map((c) => ({ id: c.id, label: phrase(c.label), detail: phrase(c.caption), disabled: c.disabled || saving }))}
          onChange={(id) => { if (id !== 'agent') store.setBotSandbox(bot, { hold: id }) }}
        />
      </VStack>
      {sandbox.inEffect === 'codync' ? <FolderRows bot={bot} sandbox={sandbox} saving={saving} /> : null}
      {sandbox.inEffect === 'codync' && sandbox.network ? <NetworkRows bot={bot} sandbox={sandbox} saving={saving} phrase={phrase} /> : null}
      <AppThreadsRow bot={bot} sandbox={sandbox} saving={saving} phrase={phrase} />
    </CardSection>
  )
}

/** The folders a bot in Codync's sandbox may change: its own and its projects always, and the ones added here. */
function FolderRows({ bot, sandbox, saving }: { bot: Bot; sandbox: BotSandbox; saving: boolean }) {
  const tr = useTr()
  const store = useStore()
  const [picking, setPicking] = useState(false)
  const gaps = store.hello?.sandbox?.gaps ?? []
  return (
    <VStack gap={10}>
      <HStack gap={8}>
        <Text grow>{tr('Folders it can change')}</Text>
        <IconButton title="Add folder" icon="plus" size={24} disabled={saving} onClick={() => setPicking(true)} />
      </HStack>
      {sandbox.folders.map((folder) => (
        <FolderRow key={folder.path} folder={folder} saving={saving} onRemove={() => store.setBotSandbox(bot, { writable: withoutFolder(sandbox, folder.path) })} />
      ))}
      {gaps.length ? (
        <Text size="caption" tone="secondary"><Text size="caption" tone="attention">{tr('Partly supported')}</Text>{`: ${gaps.map((gap) => tr(gap)).join('; ')}`}</Text>
      ) : null}
      <Sheet open={picking} onClose={() => setPicking(false)} width={460} height={520}>
        <FolderPicker
          start={bot.projects[0] ?? store.hello?.home ?? null}
          onPick={(path) => {
            const writable = withFolder(sandbox, path)
            if (writable) store.setBotSandbox(bot, { writable })
            setPicking(false)
          }}
        />
      </Sheet>
    </VStack>
  )
}

function FolderRow({ folder, saving, onRemove }: { folder: SandboxFolder; saving: boolean; onRemove: () => void }) {
  const tr = useTr()
  return (
    <HStack gap={8} className="fade-in">
      <IconSlot width={18} tone="secondary"><Icon name="folder" size={14} /></IconSlot>
      <VStack gap={2} align="flex-start" grow shrink>
        <Text truncate>{folder.kind === 'own' ? tr("Bot's folder") : lastPathComponent(folder.path)}</Text>
        <Text size="caption" tone="secondary" truncate title={folder.path}>{folder.path}</Text>
        {folder.refused ? <Text size="caption" tone="attention">{tr(folder.refused)}</Text> : null}
      </VStack>
      {folder.kind === 'added'
        ? <IconButton title="Remove folder" icon="minus.circle" size={24} disabled={saving} onClick={onRemove} />
        : <Text size="caption" tone="secondary">{tr(folder.kind === 'own' ? 'Always included' : 'Project')}</Text>}
    </HStack>
  )
}

/** Where the bot may connect to in Codync's sandbox, and what it may reach besides its model where that is limited. */
function NetworkRows({ bot, sandbox, saving, phrase }: { bot: Bot; sandbox: BotSandbox; saving: boolean; phrase: (p: Phrase) => string }) {
  const store = useStore()
  const network = sandbox.network ?? 'open'
  const domains = sandbox.domains ?? []
  const ports = sandbox.localPorts ?? []
  return (
    <VStack gap={10}>
      <GroupLabel title="Network" />
      {networkPicks(sandbox)
        ? <SegmentedChoice selection={network} options={[...networkChoices]} onChange={(id) => store.setBotSandbox(bot, { network: id })} />
        : null}
      <Text size="caption" tone="secondary">{phrase(networkCaption(sandbox))}</Text>
      {network === 'allowlist' ? (
        <TypedList
          title="Domains" add="Add domain" remove="Remove domain" icon="globe" items={domains} saving={saving}
          placeholder="registry.npmjs.org" hint="A domain such as example.com. *.example.com covers its subdomains."
          typed={(text) => text.trim() || null}
          onAdd={(domain, again) => { const next = withItem(domains, domain); if (next) store.setBotSandbox(bot, { domains: next }, again) }}
          onRemove={(domain) => store.setBotSandbox(bot, { domains: domains.filter((d) => d !== domain) })}
        />
      ) : null}
      {network !== 'open' ? (
        <TypedList
          title="Local ports" add="Add port" remove="Remove port" icon="network" items={ports.map(String)} saving={saving} inputMode="numeric"
          placeholder="11434" hint="A port on this computer the bot may connect to: 11434 for Ollama, 1234 for LM Studio, or your own server's."
          typed={(text) => typedPort(text)?.toString() ?? null}
          onAdd={(port, again) => { const next = withItem(ports, Number(port)); if (next) store.setBotSandbox(bot, { localPorts: next }, again) }}
          onRemove={(port) => store.setBotSandbox(bot, { localPorts: ports.filter((p) => p !== Number(port)) })}
        />
      ) : null}
    </VStack>
  )
}

/** A list the user types into: `typed` reads what was typed, null while it isn't one; `onAdd` calls `again` when the host
 *  refused it, so it comes back to be corrected. */
function TypedList({ title, add, remove, icon, items, saving, placeholder, hint, inputMode, typed, onAdd, onRemove }: {
  title: string
  add: string
  remove: string
  icon: string
  items: string[]
  saving: boolean
  placeholder: string
  hint: string
  inputMode?: 'numeric'
  typed: (text: string) => string | null
  onAdd: (item: string, again: () => void) => void
  onRemove: (item: string) => void
}) {
  const tr = useTr()
  const [typing, setTyping] = useState<string | null>(null)
  const item = typed(typing ?? '')
  const submit = () => {
    if (!item) return
    onAdd(item, () => setTyping(typing))
    setTyping(null)
  }
  return (
    <VStack gap={10} className="fade-in">
      <HStack gap={8}>
        <Text grow>{tr(title)}</Text>
        <IconButton title={add} icon="plus" size={24} disabled={saving} onClick={() => setTyping('')} />
      </HStack>
      {items.map((it) => (
        <HStack key={it} gap={8} className="fade-in">
          <IconSlot width={18} tone="secondary"><Icon name={icon} size={14} /></IconSlot>
          <Text truncate grow title={it}>{it}</Text>
          <IconButton title={remove} icon="minus.circle" size={24} disabled={saving} onClick={() => onRemove(it)} />
        </HStack>
      ))}
      <Dialog
        open={typing !== null}
        title={tr(add)}
        message={tr(hint)}
        actions={[{ title: 'Add', disabled: !item, action: submit }]}
        onClose={() => setTyping(null)}
      >
        <DialogField value={typing ?? ''} onChange={setTyping} onSubmit={submit} placeholder={placeholder} label={tr(title)} inputMode={inputMode} />
      </Dialog>
    </VStack>
  )
}

/** Whether threads outside apps start on the bot stay isolated: turning it off names the risk and asks once more. */
function AppThreadsRow({ bot, sandbox, saving, phrase }: { bot: Bot; sandbox: BotSandbox; saving: boolean; phrase: (p: Phrase) => string }) {
  const tr = useTr()
  const store = useStore()
  const [confirming, setConfirming] = useState(false)
  const { on, locked, caption } = appIsolation(sandbox)
  return (
    <VStack gap={10}>
      <GroupLabel title="Threads outside apps start here" />
      <Switch on={on} disabled={locked || saving} onChange={(next) => (next ? store.setBotSandbox(bot, { isolateApps: true }) : setConfirming(true))}>
        <VStack gap={2}>
          <Text>{tr('Run in a sandbox')}{on ? null : <Text tone="attention">{` · ${tr('Not isolated')}`}</Text>}</Text>
          <Text size="compactSecondary" tone="secondary">{phrase(caption)}</Text>
        </VStack>
      </Switch>
      <Dialog
        open={confirming}
        title={tr("Run outside apps' threads without a sandbox?")}
        message={
          <VStack gap={8}>
            <Text>{tr('Levels below Allow then act on your computer directly too. For example:')}</Text>
            <Text>{`• ${tr('A thread Cursor started reads a harmful web page, and follows it to your SSH keys.')}`}</Text>
            <Text>{`• ${tr("It can also read Codync's sign-in files, and could use them to change your bots.")}`}</Text>
            <Text>{tr('Turn this off only if you trust every app you connect.')}</Text>
          </VStack>
        }
        actions={[{ title: "Don't isolate", destructive: true, action: () => store.setBotSandbox(bot, { isolateApps: false }) }]}
        onClose={() => setConfirming(false)}
      />
    </VStack>
  )
}
