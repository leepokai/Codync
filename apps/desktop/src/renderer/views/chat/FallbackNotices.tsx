import { modelFallbackPhrase, resendPhrase } from '@shared/fallbacks'
import { fill } from '@shared/fill'
import type { Entry, ModelFallback, Resend } from '@shared/models'
import { Button } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { HStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'

/** Every agent of the chain rests: the turn goes out again when the first resets, which Cancel calls off while it waits. */
export function ResendNotice({ entry, resend }: { entry: Entry; resend: Resend }) {
  const tr = useTr()
  const store = useStore()
  const phrase = resendPhrase(resend, Date.now())
  return (
    <HStack justify="center" gap={8} className="fade-in">
      <Icon name={resend.state === 'pending' ? 'clock' : resend.state === 'sent' ? 'arrow.clockwise' : 'xmark'} size={10} color="var(--secondary)" />
      <Text size="footnote" tone="secondary">{fill(tr(phrase.key), phrase.values)}</Text>
      {resend.state === 'pending' ? <Button kind="secondary" onClick={() => store.cancelResend(entry.botId)}>Cancel</Button> : null}
    </HStack>
  )
}

/** One model of the login reached its own limit, and the next model of that agent carries on. */
export function ModelFallbackNotice({ change }: { change: ModelFallback }) {
  const tr = useTr()
  const phrase = modelFallbackPhrase(change)
  return (
    <HStack justify="center" gap={6}>
      <Icon name="arrow.turn.down.right" size={10} color="var(--secondary)" />
      <Text size="footnote" tone="secondary">{fill(tr(phrase.key), phrase.values)}</Text>
    </HStack>
  )
}
