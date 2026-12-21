import { Action } from '../../components/Primitives'
import { useEffect, useMemo, useState } from 'react'
import type { BotDraft } from '@shared/models'
import { Icon } from '../../components/Icon'
import { ModalHeader } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { encodeTemplate } from '../../lib/bot-template'
import { useTr } from '../../lib/use-language'
import './bots.css'

/** A portable settings snapshot, with no conversation identity or runtime state. */
export function BotTemplateView({ draft }: { draft: BotDraft }) {
  const tr = useTr()
  const encoded = useMemo(() => encodeTemplate(draft), [draft])
  const [copied, setCopied] = useState(false)

  const copy = () => {
    void navigator.clipboard.writeText(encoded).then(() => setCopied(true))
  }

  // Return copies (the default action).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Enter' && !e.isComposing) {
        e.preventDefault()
        copy()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  })

  return (
    <VStack className="bot-template tw:w-140 tw:max-h-140 tw:bg-background">
      <ModalHeader icon="square.on.square" title={tr(`Create template`)} subtitle={draft.name} />
      <VStack gap={16} className="bot-template-body tw:[flex:1_1_auto] tw:min-h-0 tw:[padding:4px_20px_20px] scroll-edges">
        <Text size="body" tone="secondary">{tr(`Copy this bot’s settings to reuse as a template. Conversation history and conversation ID are excluded.`)}</Text>
        <div className="bot-template-code tw:[flex:0_1_auto] tw:min-h-0 tw:overflow-y-auto tw:bg-surface tw:[border-radius:var(--radius-m)] tw:[&_pre]:m-0 tw:[&_pre]:p-4 tw:[&_pre]:[font-family:var(--mono)] tw:[&_pre]:[font-size:var(--text-callout)] tw:[&_pre]:font-normal tw:[&_pre]:whitespace-pre-wrap tw:[&_pre]:[word-break:break-word]">
          <pre className="selectable">
            {encoded}
          </pre>
        </div>
        <HStack gap={8}>
          <Text size="caption" tone="secondary" grow>{tr(`Includes workspace preferences and agent configuration.`)}</Text>
          <Action className="press bot-template-copy tw:flex tw:items-center tw:gap-1.5 tw:[min-height:calc(30px_*_var(--scale))] tw:py-0 tw:px-3.5 tw:rounded-full tw:bg-accent-fill tw:text-on-accent tw:[font-size:var(--text-body)] tw:font-semibold" onClick={copy}>
            <Icon key={copied ? 'checkmark' : 'square.on.square'} name={copied ? 'checkmark' : 'square.on.square'} size={13} weight="semibold" className="fade-in" />
            {tr(copied ? 'Copied' : 'Copy template')}
          </Action>
        </HStack>
      </VStack>
    </VStack>
  )
}
