import { Action } from './Primitives'
import { useEffect, useState } from 'react'
import { Spinner } from './Controls'
import { Icon } from './Icon'
import { LevelDots, type LevelSample } from './LevelDots'
import { HStack } from './Stack'
import { Text } from './Text'
import './recording-pill.css'
import { useTr } from '../lib/use-language'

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

/** What the pill shows and ends: a message box's `Dictation`, by its shape, as components import no views. */
interface PillDictation extends LevelSample {
  phase: 'idle' | 'downloading' | 'listening' | 'transcribing'
  downloadLabel: string | null
  startedAt: number
  finish(): void
  cancelDownload(): void
}

/**
 * Dictation in progress, in place of the mic: stop, the time since it started, and dots that
 * follow the microphone's level. Before it listens, `downloading` the language's speech model:
 * cancel, and how far that is. `transcribing` once a recording waits for its transcript.
 * `color` defaults to the text color.
 */
export function RecordingPill({ dictation, color, className = '' }: { dictation: PillDictation; color?: string; className?: string }) {
  const tr = useTr()
  const elapsed = useElapsed(dictation.startedAt)
  if (dictation.phase === 'transcribing') {
    return (
      <HStack as="span" gap={6} className={`recording-pill transcribing ${className}`}>
        <Spinner size={12} />
        <Text tone="secondary">{tr(`Transcribing…`)}</Text>
      </HStack>
    )
  }
  if (dictation.phase === 'downloading') {
    return (
      <HStack as="span" gap={6} className={`recording-pill ${className}`}>
        <Action type="button" className="recording-stop" aria-label={tr('Cancel')} title={tr('Cancel')} onClick={() => dictation.cancelDownload()}>
          <Icon name="xmark" size={11} weight="semibold" scaled={false} />
        </Action>
        <Spinner size={12} />
        <Text tabular tone="secondary">{dictation.downloadLabel}</Text>
      </HStack>
    )
  }
  return (
    <HStack as="span" gap={6} className={`recording-pill ${className}`}>
      <Action type="button" className="recording-stop" aria-label={tr('Stop dictating')} title={tr('Stop dictating')} onClick={() => dictation.finish()}>
        <Icon name="stop.fill" size={11} scaled={false} />
      </Action>
      <Text tabular tone="text">{elapsed}</Text>
      <LevelDots sample={() => dictation} color={color} width={32} height={12} label={tr('Listening')} />
    </HStack>
  )
}
