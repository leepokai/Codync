import { useEffect, useState, type FormEvent } from 'react'
import { Button } from '../components/Controls'
import { HStack } from '../components/Stack'
import { Text } from '../components/Text'
import { useTr } from '../lib/use-language'
import { useApp } from '../store/context'

/**
 * What a client-only app shows in the chat's place (and any app with no host yet): paste the pairing link another
 * computer's Codync shows, and its bots arrive in the sidebar. The same link the phones scan, dialed over the
 * computer's own address (`main/remote-computers.ts`); the computer still asks its user before letting this app in.
 */
export function RemoteConnectView({ compact = false }: { compact?: boolean }) {
  const tr = useTr()
  const app = useApp()
  const [link, setLink] = useState(app.pendingPairLink ?? '')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  // A link opened on this computer after the view mounted still fills the field.
  useEffect(() => {
    if (app.pendingPairLink) setLink(app.pendingPairLink)
  }, [app.pendingPairLink])

  const connect = async (event?: FormEvent) => {
    event?.preventDefault()
    if (!link.trim() || busy) return
    setBusy(true)
    setError(null)
    // The pairing itself is the model's (`AppModel.pairFromLink`); this form only shows its outcome. A failed
    // attempt keeps the link so it can be corrected instead of pasted again.
    const problem = await app.pairFromLink(link)
    setError(problem)
    setBusy(false)
    if (problem === null) setLink('')
  }

  return (
    <form className={`empty-state ${compact ? 'local-recovery' : ''}`} onSubmit={(e) => void connect(e)}>
      <Text as="div" size={compact ? 'callout' : 'title3'} weight="semibold" tone="text">{tr('Connect to a computer')}</Text>
      <Text as="div" size="callout" tone="secondary" className="empty-state-message">
        {tr('On the computer, run codync-host pair and paste the link it shows. Its bots appear here, and it asks you to approve this app once.')}
      </Text>
      <HStack gap={8} className="empty-state-action">
        <input
          className="settings-field"
          aria-label={tr('Pairing link')}
          placeholder="codync://pair?v=3&…"
          value={link}
          spellCheck={false}
          disabled={busy}
          onChange={(e) => setLink(e.target.value)}
        />
        <Button kind={compact ? 'secondary' : 'primary'} onClick={() => void connect()} disabled={busy || !link.trim()}>
          {busy ? tr('Connecting…') : tr('Connect')}
        </Button>
      </HStack>
      {error ? <Text as="div" size="callout" tone="danger" className="empty-state-message">{error}</Text> : null}
    </form>
  )
}
