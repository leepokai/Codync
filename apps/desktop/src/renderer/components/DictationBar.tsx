import { useEffect, useState } from 'react'
import { useTr } from '../lib/use-language'
import { Spinner } from './Controls'
import './dictation-bar.css'
import { Icon } from './Icon'
import { Action } from './Primitives'
import { HStack } from './Stack'
import { Text } from './Text'
import { VoiceWave } from './VoiceWave'

/** What the bar shows and ends: a message box's `Dictation`, by its shape, as components import no views. */
interface BarDictation {
  phase: 'idle' | 'downloading' | 'listening' | 'transcribing'
  downloadLabel: string | null
  startedAt: number
  /** The microphone's level, read every frame. */
  level: number
  finish(): void
  discard(): void
}

/** m:ss since `startedAt`, updated every second. */
function useElapsed(startedAt: number) {
  const [now, setNow] = useState(() => Date.now())
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000)
    return () => clearInterval(timer)
  }, [])
  const seconds = Math.max(0, Math.floor((now - startedAt) / 1000))
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, '0')}`
}

/**
 * A dictation in progress, in a message box's row beside its send: an X that drops it, the voice as it is recorded over all
 * the width between, and stop. The same bar says how far the language's speech model is, the first time, and that a
 * recording waits for its transcript.
 */
export function DictationBar({ dictation }: { dictation: BarDictation }) {
  const tr = useTr()
  const waiting = dictation.phase === 'transcribing' ? tr('Transcribing…') : dictation.phase === 'downloading' ? dictation.downloadLabel : null
  return (
    // A click leaves the focus in the box, where typing goes on.
    <div className="dictation-bar" onMouseDown={(e) => e.preventDefault()}>
      <Action type="button" className="press dictation-button discard" aria-label={tr('Discard dictation')} title={tr('Discard dictation')} onClick={() => dictation.discard()}>
        <Icon name="xmark" size={11} weight="bold" />
      </Action>
      {waiting === null ? (
        <>
          <Listening dictation={dictation} />
          <Action type="button" className="press dictation-button" aria-label={tr('Stop dictating')} title={tr('Stop dictating')} onClick={() => dictation.finish()}>
            <Icon name="stop.fill" size={11} />
          </Action>
        </>
      ) : (
        <HStack as="span" gap={8} className="dictation-middle dictation-waiting">
          <Spinner size={12} />
          <Text tabular truncate tone="secondary">{waiting}</Text>
        </HStack>
      )}
    </div>
  )
}

/** The wave, and for a screen reader that it listens and for how long, which the bar itself doesn't show. */
function Listening({ dictation }: { dictation: BarDictation }) {
  const label = `${useTr()('Listening')}, ${useElapsed(dictation.startedAt)}`
  return (
    <span role="timer" aria-label={label} className="dictation-middle">
      <VoiceWave level={() => dictation.level} className="dictation-wave" />
    </span>
  )
}
