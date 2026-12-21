import { useRef } from 'react'
import { Button } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { SheetPage } from '../../components/Overlay'
import { HStack, Spacer } from '../../components/Stack'
import { Text } from '../../components/Text'
import { ThinkingOrb } from '../../components/ThinkingOrb'
import { trackSetupTerminalFailure } from '../../store/analytics'
import { useHostTerminal } from '../../components/use-host-terminal'
import { useApp, useStore } from '../../store/context'
import type { Backend } from '@shared/models'
import { market, type AuthMethod } from './market-models'
import { ScreenHeader } from './pieces'
import { useTr } from '../../lib/use-language'

/**
 * Signing in to an agent, live: the command runs in a terminal on the computer and this screen is that terminal
 * (links open here). Installs have their own sheet (InstallSheet.tsx), since they run on without it.
 */
export function SetupTerminalView({ backend, method, loginProfile, back }: {
  backend: Backend
  /** A terminal sign-in method the agent offered; null runs Codync's own command. */
  method?: AuthMethod | null
  /** The login profile a sign-in is for; none signs in the computer's own login. */
  loginProfile?: string
  /** Back to the agent's sheet (the terminal is a step inside it). */
  back: () => void
}) {
  const tr = useTr()
  const store = useStore()
  // Not `store.isLoopback`: another computer's tunnel is loopback too, and its browser isn't this one.
  const loginMode = store === useApp().local ? 'browser' : undefined
  const surface = useRef<HTMLDivElement>(null)
  const { exitCode, error } = useHostTerminal(surface, [backend.id, method?.id, loginProfile].join('/'), {
    open: (client, cols, rows) => market.agentSetup(client, backend.id, 'login', method?.id ?? null, cols, rows, loginProfile, loginMode),
    // Leaving the screen ends whatever is still running.
    closeOnLeave: true,
    onExit: () => void store.refreshBackends(),
    onFailure: trackSetupTerminalFailure,
  })

  const title = method?.name ?? `Sign in to ${backend.name}`
  return (
    <SheetPage>
      <ScreenHeader title={title} onBack={back} />
      <div className="setup-terminal tw:flex-1 tw:min-h-0 tw:[padding:6px_10px_0] tw:[&_.xterm]:h-full">
        <div ref={surface} className="setup-terminal-surface tw:w-full tw:h-full" />
      </div>
      <HStack gap={8} className="setup-terminal-status tw:py-2.5 tw:px-4 tw:[font-size:var(--text-caption)] tw:font-normal">
        {error ? (
          <Text tone="danger" lines={2}>{error}</Text>
        ) : exitCode === 0 ? null : exitCode !== null ? (
          <>
            <Icon name="exclamationmark.circle.fill" size={10} color="var(--warning)" />
            <Text tone="secondary" lines={2}>{tr('Ended with an error ({code}).').replaceAll('{code}', () => String(exitCode))}</Text>
          </>
        ) : (
          <>
            <ThinkingOrb size={14} color="var(--secondary)" />
            <Text tone="secondary" lines={2}>{tr('Running on {name}. Links open on this device.').replaceAll('{name}', () => store.hostName)}</Text>
          </>
        )}
        <Spacer />
        {exitCode !== null ? <Button className="fade-in" onClick={back}>Done</Button> : null}
      </HStack>
    </SheetPage>
  )
}
