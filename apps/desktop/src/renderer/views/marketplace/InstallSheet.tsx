import { useEffect, useRef, useState } from 'react'
import { Button, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { SheetPage } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { useHostTerminal } from '../../components/use-host-terminal'
import { useStore } from '../../store/context'
import { useCopied } from '../../lib/use-copied'
import { useTr } from '../../lib/use-language'
import { fill } from '@shared/fill'
import type { Backend } from '@shared/models'
import { installPhase, installTexts, type InstallPhase } from '@shared/install-phase'
import { setupFor } from '@shared/agent-setups'
import { market } from './market-models'
import { ScreenHeader } from './pieces'
import { AgentTile } from './AgentSheet'

/**
 * Installing an agent, or Codync's Node.js: the install runs on the computer on its own, so this sheet only watches
 * it. Closing it (Continue in background) leaves it running; opening it again attaches to the same run. The agent,
 * where it installs and how it stands come first; the installer's own output is folded under Details.
 */
export function InstallSheet({ backend, step, back }: {
  /** Null only for the `node` step, which belongs to the computer. */
  backend: Backend | null
  step: 'install' | 'node'
  back: () => void
}) {
  const tr = useTr()
  const store = useStore()
  const surface = useRef<HTMLDivElement>(null)
  // A new attempt is a new run on the computer (the one that failed makes way for it).
  const [attempt, setAttempt] = useState(0)
  const [details, setDetails] = useState(false)
  const [copied, copy] = useCopied()
  const terminal = useHostTerminal(surface, [backend?.id, step, attempt].join('/'), {
    // The run the computer has, ended or not, so its log shows; only Try again (or none at all) starts one.
    open: async (client, cols, rows) => (attempt === 0 ? setupFor(store.agentSetups, backend?.id ?? '', step)?.term : undefined)
      ?? market.agentSetup(client, backend?.id ?? '', step, null, cols, rows),
    // It belongs to the computer now: leaving lets it run on.
    closeOnLeave: false,
    autoFocus: false,
    onExit: () => void store.refreshBackends(),
  })
  const setup = store.agentSetups.find((s) => s.term === terminal.termId) ?? null
  const phase = installPhase({ error: terminal.error, exitCode: terminal.exitCode, state: setup?.state ?? null, printed: terminal.latest !== '' })
  const name = step === 'node' ? 'Node.js' : (backend?.name ?? tr('the agent'))
  const texts = installTexts(phase, { code: terminal.exitCode, error: terminal.error })
  const detail = texts.raw ?? fill(tr(texts.detail), { name, computer: store.hostName, code: String(terminal.exitCode ?? '') })

  // Watching it is seeing how it went: no notice for it in Extensions.
  useEffect(() => {
    if (terminal.termId && store.setupNotices.some((n) => n.term === terminal.termId)) store.dismissSetupNotice(terminal.termId)
  }, [terminal.termId, store.setupNotices])
  // A question can only be answered in the terminal: show it and give it the keys.
  useEffect(() => {
    if (phase !== 'needsInput') return
    setDetails(true)
    terminal.focus()
  }, [phase])

  const toggleDetails = () => {
    setDetails(!details)
    // Keys only go somewhere while it runs.
    if (!details && (phase === 'preparing' || phase === 'installing' || phase === 'needsInput')) terminal.focus()
  }
  const stop = () => {
    const client = store.client
    if (client && terminal.termId) void client.call('termClose', { term: terminal.termId }).catch(() => {})
    back()
  }
  const command = setup?.command ?? ''

  return (
    <SheetPage>
      <ScreenHeader title={step === 'node' ? 'Add Node.js' : 'Install'} onBack={back} />
      <div className={`install-sheet${details ? ' with-details' : ''}`}>
        <VStack gap={16} className="install-summary">
          <HStack gap={12}>
            {step === 'node'
              ? <span className="agent-tile install-tile"><Icon name="shippingbox" size={22} color="var(--text)" /></span>
              : <AgentTile registry={backend?.registry ?? backend?.id} icon={26} tile={44} radius={12} />}
            <VStack gap={2} grow shrink>
              <Text size="headline" weight="semibold" tone="text" truncate>{name}</Text>
              <Text size="caption" tone="tertiary" truncate>{fill(tr('On {name}'), { name: store.hostName })}</Text>
            </VStack>
          </HStack>
          <HStack gap={12} align="flex-start" className="install-status" role="status" aria-live="polite">
            <PhaseMark phase={phase} />
            <VStack gap={2} grow shrink>
              <Text size="body" weight="medium" tone="text">{tr(texts.title)}</Text>
              <Text size="subheadline" tone={texts.raw ? 'danger' : 'secondary'} lines={3} className="selectable">{detail}</Text>
              {(phase === 'installing' || phase === 'needsInput') && terminal.latest ? (
                <Text size="caption" tone="tertiary" mono truncate className="install-latest">{terminal.latest}</Text>
              ) : null}
            </VStack>
          </HStack>
          {command ? <Text size="caption" mono tone="secondary" className="install-command selectable">{command}</Text> : null}
        </VStack>
        <HStack gap={4} className="install-details-bar">
          <button className="press install-details-toggle" aria-expanded={details} onClick={toggleDetails}>
            <Text size="caption" weight="medium" tone="secondary">{tr('Details')}</Text>
            <Icon name="chevron.right" size={9} weight="semibold" color="var(--secondary)" className={`install-chevron${details ? ' open' : ''}`} />
          </button>
          <Spacer />
          {details ? <IconButton title={copied ? 'Copied' : 'Copy log'} icon={copied ? 'checkmark' : 'doc.on.doc'} size={24} onClick={() => copy(terminal.text())} /> : null}
        </HStack>
        {/* Mounted while folded, so it keeps the whole log and opens on it at once. */}
        <div className="install-log" aria-hidden={!details}>
          <div ref={surface} className="setup-terminal-surface" />
        </div>
      </div>
      <HStack gap={8} className="install-actions">
        {phase === 'failed' ? <Button kind="secondary" onClick={() => copy(terminal.text())}>{copied ? 'Copied' : 'Copy log'}</Button> : null}
        {phase === 'preparing' || phase === 'installing' || phase === 'needsInput' ? <Button kind="secondary" onClick={stop}>Stop</Button> : null}
        <Spacer />
        {phase === 'done' ? <Button onClick={back}>Done</Button>
          : phase === 'failed' ? <Button onClick={() => setAttempt(attempt + 1)}>Try again</Button>
          : <Button onClick={back}>Continue in background</Button>}
      </HStack>
    </SheetPage>
  )
}

/** How it stands, at a glance: the orb while it works, a mark once it waits or ended. */
function PhaseMark({ phase }: { phase: InstallPhase }) {
  return (
    <span className="install-mark" aria-hidden>
      {phase === 'done' ? <Icon name="checkmark.circle.fill" size={20} color="var(--text)" />
        : phase === 'failed' ? <Icon name="exclamationmark.circle.fill" size={20} color="var(--danger)" />
        : phase === 'needsInput' ? <Icon name="exclamationmark.bubble.fill" size={20} color="var(--attention)" />
        : <ThinkingOrb size={20} color="var(--secondary)" />}
    </span>
  )
}
