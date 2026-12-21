import { Action } from '../../components/Primitives'
import { useEffect, useRef, useState } from 'react'
import { Button, IconButton } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { SheetPage } from '../../components/Overlay'
import { HStack, Spacer, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { trackSetupTerminalFailure } from '../../store/analytics'
import { useHostTerminal } from '../../components/use-host-terminal'
import { useStore } from '../../store/context'
import { useCopied } from '../../lib/use-copied'
import { useTr } from '../../lib/use-language'
import { fill } from '@shared/fill'
import type { Backend } from '@shared/models'
import { installPhase, installTexts, isLivePhase, type InstallPhase } from '@shared/install-phase'
import { runToOpen, setupFor } from '@shared/agent-setups'
import { market } from './market-models'
import { ScreenHeader } from './pieces'
import { AgentTile } from './AgentSheet'

/**
 * Installing an agent, or Codync's Node.js: the install runs on the computer on its own, so this sheet only watches
 * it. Closing it (Continue in background) leaves it running; opening it again attaches to the same run. The agent,
 * where it installs and how it stands come first; the installer's own output is folded under Details.
 */
/** How long an install is Preparing before it reads Installing, printed or not. */
const UNDERWAY_MS = 3000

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
  // A host before background installs ends an install when its terminal closes: there it is watched to the end.
  const runsOn = store.runsSetups
  // Stop pressed before the computer answered with the run: it ends once the answer comes.
  const stopped = useRef(false)
  const terminal = useHostTerminal(surface, [backend?.id, step, attempt].join('/'), {
    // The run going on, or the one that failed so its log shows; Try again (or no such run) starts one.
    open: async (client, cols, rows) => {
      const term = (attempt === 0 ? runToOpen(setupFor(store.agentSetups, backend?.id ?? '', step))?.term : undefined)
        ?? await market.agentSetup(client, backend?.id ?? '', step, null, cols, rows)
      // eslint-disable-next-line no-restricted-syntax -- a terminal the computer already closed needs nothing more
      if (stopped.current) void client.call('termClose', { term }).catch(() => {})
      return term
    },
    // It belongs to the computer now: leaving lets it run on.
    closeOnLeave: !runsOn,
    autoFocus: false,
    onExit: () => void store.refreshBackends(),
    onFailure: trackSetupTerminalFailure,
  })
  const setup = store.agentSetups.find((s) => s.term === terminal.termId) ?? null
  // npm prints nothing readable until it ends: a few seconds in, it is installing all the same.
  const [underway, setUnderway] = useState(false)
  useEffect(() => {
    setUnderway(false)
    if (!terminal.termId) return
    const timer = setTimeout(() => setUnderway(true), UNDERWAY_MS)
    return () => clearTimeout(timer)
  }, [terminal.termId])
  const phase = installPhase({ error: terminal.error, exitCode: terminal.exitCode, state: setup?.state ?? null, printed: terminal.latest !== '' || underway })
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
    if (!details && isLivePhase(phase)) terminal.focus()
  }
  const stop = () => {
    stopped.current = true
    const client = store.client
    // eslint-disable-next-line no-restricted-syntax -- a terminal the computer already closed needs nothing more
    if (client && terminal.termId) void client.call('termClose', { term: terminal.termId }).catch(() => {})
    back()
  }
  const command = setup?.command ?? ''

  return (
    <SheetPage>
      <ScreenHeader title={step === 'node' ? 'Add Node.js' : 'Install'} onBack={back} />
      <div className={`install-sheet tw:flex-1 tw:min-h-0 tw:flex tw:flex-col tw:justify-center tw:gap-3 tw:[padding:8px_24px_0] tw:[&.with-details]:justify-start tw:[&.with-details]:pt-3 tw:[&.with-details_.install-log]:flex-1 tw:[&.with-details_.install-log]:h-auto tw:[&.with-details_.install-log]:min-h-35 tw:[&.with-details_.install-log]:py-2 tw:[&.with-details_.install-log]:px-2.5 ${details ? ' with-details' : ''}`}>
        <VStack gap={16} className="install-summary tw:w-full">
          <HStack gap={12}>
            {step === 'node'
              ? <span className="agent-tile tw:flex-none tw:grid tw:[place-items:center] tw:[background:var(--bubble-agent)] tw:text-text install-tile tw:w-11 tw:h-11 tw:[border-radius:12px]"><Icon name="shippingbox" size={22} color="var(--text)" /></span>
              : <AgentTile registry={backend?.registry ?? backend?.id} icon={26} tile={44} radius={12} />}
            <VStack gap={2} grow shrink>
              <Text size="headline" weight="semibold" tone="text" truncate>{name}</Text>
              <Text size="caption" tone="tertiary" truncate>{fill(tr('On {name}'), { name: store.hostName })}</Text>
            </VStack>
          </HStack>
          <HStack gap={12} align="flex-start" className="install-status tw:p-3.5 tw:[border-radius:var(--radius-l)] tw:bg-field" role="status" aria-live="polite">
            <PhaseMark phase={phase} />
            <VStack gap={2} grow shrink>
              <Text size="body" weight="medium" tone="text">{tr(texts.title)}</Text>
              <Text size="subheadline" tone={texts.raw ? 'danger' : 'secondary'} lines={3} className="selectable">{detail}</Text>
              {(phase === 'installing' || phase === 'needsInput') && terminal.latest ? (
                <Text size="caption" tone="tertiary" mono truncate className="install-latest tw:mt-1 tw:max-w-full">{terminal.latest}</Text>
              ) : null}
            </VStack>
          </HStack>
          {command ? <Text size="caption" mono tone="secondary" className="install-command tw:py-2 tw:px-2.5 tw:[border-radius:var(--radius-s)] tw:bg-field tw:wrap-anywhere selectable">{command}</Text> : null}
        </VStack>
        <HStack gap={4} className="install-details-bar tw:min-h-6">
          <Action className="press install-details-toggle tw:inline-flex tw:items-center tw:gap-1 tw:py-0.5 tw:px-1 tw:[margin-left:-4px] tw:[border-radius:var(--radius-xs)] tw:hover:bg-field" aria-expanded={details} onClick={toggleDetails}>
            <Text size="caption" weight="medium" tone="secondary">{tr('Details')}</Text>
            <Icon name="chevron.right" size={9} weight="semibold" color="var(--secondary)" className={`install-chevron tw:[transition:transform_0.2s_ease] tw:[&.open]:[transform:rotate(90deg)] tw:motion-reduce:[transition:none] ${details ? ' open' : ''}`} />
          </Action>
          <Spacer />
          {details ? <IconButton title={copied ? 'Copied' : 'Copy log'} icon={copied ? 'checkmark' : 'doc.on.doc'} size={24} onClick={() => copy(terminal.text())} /> : null}
        </HStack>
        {/* Mounted while folded, so it keeps the whole log and opens on it at once. */}
        <div className="install-log tw:h-0 tw:overflow-hidden tw:[border-radius:var(--radius-m)] tw:bg-field tw:[transition:height_0.25s_ease,_padding_0.25s_ease] tw:[&_.xterm]:h-full tw:[&_.xterm-viewport]:[scrollbar-width:none] tw:[&_.setup-terminal-surface]:h-full tw:motion-reduce:[transition:none]" aria-hidden={!details}>
          <div ref={surface} className="setup-terminal-surface tw:w-full tw:h-full" />
        </div>
      </div>
      <HStack gap={8} className="install-actions tw:[padding:12px_24px_16px]">
        {phase === 'failed' ? <Button kind="secondary" onClick={() => copy(terminal.text())}>{copied ? 'Copied' : 'Copy log'}</Button> : null}
        {isLivePhase(phase) ? <Button kind="secondary" onClick={stop}>Stop</Button> : null}
        <Spacer />
        {phase === 'done' ? <Button onClick={back}>Done</Button>
          : phase === 'failed' ? <Button onClick={() => setAttempt(attempt + 1)}>Try again</Button>
          : runsOn ? <Button onClick={back}>Continue in background</Button>
          : null}
      </HStack>
    </SheetPage>
  )
}

/** How it stands, at a glance: the orb while it works, a mark once it waits or ended. */
function PhaseMark({ phase }: { phase: InstallPhase }) {
  return (
    <span className="install-mark tw:grid tw:[place-items:center] tw:flex-none tw:w-5.5 tw:h-5.5" aria-hidden>
      {phase === 'done' ? <Icon name="checkmark.circle.fill" size={20} color="var(--text)" />
        : phase === 'failed' ? <Icon name="exclamationmark.circle.fill" size={20} color="var(--danger)" />
        : phase === 'needsInput' ? <Icon name="exclamationmark.bubble.fill" size={20} color="var(--attention)" />
        : <ThinkingOrb size={20} color="var(--secondary)" />}
    </span>
  )
}
