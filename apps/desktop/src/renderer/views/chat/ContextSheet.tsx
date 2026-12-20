import { useEffect, useState } from 'react'
import { cacheLine, normalizeSessionContext, type SessionContext } from '@shared/context-insight'
import { fill } from '@shared/fill'
import { compactCount } from '@shared/compact-count'
import { contextPercent, type WorkContext } from '@shared/work'
import { CardForm, CardSection, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import { ModalHeader, Sheet, SheetPage } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useScreenViewed } from '../../store/analytics'
import { useStore } from '../../store/context'
import './context-sheet.css'

/** Occupancy in the chat or thread header: a percent when the agent has reported a window, else the Context mark. */
export function ContextOccupancyButton({ context, testId, onClick }: { context: WorkContext | null | undefined; testId: string; onClick: () => void }) {
  const tr = useTr()
  return (
    <button className="chat-usage" data-testid={testId} title={tr('Context')} aria-label={context ? `${tr('Context')} ${fill(tr('{percent}%'), { percent: String(contextPercent(context)) })}` : tr('Context')} aria-haspopup="dialog" onClick={onClick}>
      {context ? <Text size="caption" weight="semibold" tone="text" tabular>{fill(tr('{percent}%'), { percent: String(contextPercent(context)) })}</Text> : <Icon name="chart.bar" size={12} />}
    </button>
  )
}

/** The Context sheet over a chat or a thread. */
export function ContextSheet({ botId, threadId, open, onClose }: { botId: string; threadId?: string; open: boolean; onClose: () => void }) {
  return (
    <Sheet open={open} onClose={onClose} width={460} maxHeight={640} dismissOnDim>
      {open ? <ContextPage botId={botId} threadId={threadId} /> : null}
    </Sheet>
  )
}

/** What this session is carrying, without a model turn: occupancy, last turn's cache, and the
 * folds the host builds from facts it owns. Never a reconstruction of the assembled request. */
function ContextPage({ botId, threadId }: { botId: string; threadId?: string }) {
  const tr = useTr()
  const store = useStore()
  const [insight, setInsight] = useState<SessionContext | null>(null)
  const [failed, setFailed] = useState(false)
  useScreenViewed('context')
  useEffect(() => {
    const client = store.client
    if (!client) {
      setFailed(true)
      return
    }
    let current = true
    void client.call('sessionContext', { botId, ...(threadId ? { threadId } : {}) }).then(
      (raw) => {
        if (current) setInsight(normalizeSessionContext(raw))
      },
      () => {
        if (current) setFailed(true)
      },
    )
    return () => {
      current = false
    }
  }, [store.client, botId, threadId])
  return (
    <SheetPage>
      <ModalHeader title={tr('Context')} />
      <CardForm>
        {insight ? <ContextBody insight={insight} threadId={threadId} /> : failed ? (
          <Text tone="secondary">{tr("Couldn't load context")}</Text>
        ) : (
          <div className="context-sheet-loading"><Spinner /></div>
        )}
      </CardForm>
    </SheetPage>
  )
}

function ContextBody({ insight, threadId }: { insight: SessionContext; threadId?: string }) {
  const tr = useTr()
  const occupancy = insight.occupancy
  const rate = insight.sessionHitRate ?? insight.lastTurn?.hitRate ?? null
  const extras = insight.ttl != null || (insight.compactions ?? 0) > 0 || insight.snapshotBytes != null
  return (
    <>
      {occupancy ? (
        <div data-testid="chat-usage-context">
          <CardSection title="Context">
            <HStack gap={8}>
              <Text weight="medium" tone="text" grow>{fill(tr('{percent}% full'), { percent: String(contextPercent(occupancy)) })}</Text>
              <Text size="footnote" tone="secondary" tabular>{fill(tr('{used} of {size} tokens'), { used: compactCount(occupancy.used), size: compactCount(occupancy.size) })}</Text>
            </HStack>
          </CardSection>
        </div>
      ) : null}
      <div data-testid="chat-usage-cache">
        <CardSection title="Cache">
          <VStack gap={6} align="stretch">
            <Text weight="medium" tone="text">{tr(cacheLine(insight.lastTurn?.cache ?? insight.cache))}</Text>
            {rate != null ? <Text size="footnote" tone="secondary" tabular>{fill(tr('{percent}% cache hit'), { percent: String(Math.round(rate * 100)) })}</Text> : null}
          </VStack>
        </CardSection>
      </div>
      {extras ? (
        <CardSection title="Session">
          <VStack gap={6} align="stretch">
            {insight.ttl?.warmFor != null ? <Text size="footnote" tone="secondary">{fill(tr('Cache warm for {minutes} min'), { minutes: String(insight.ttl.warmFor) })}</Text> : null}
            {insight.compactions ? <Text size="footnote" tone="secondary">{fill(tr('Compacted {count} times'), { count: String(insight.compactions) })}</Text> : null}
            {insight.snapshotBytes != null ? <Text size="footnote" tone="secondary">{fill(tr("Codync's instructions: {bytes} bytes"), { bytes: String(insight.snapshotBytes) })}</Text> : null}
          </VStack>
        </CardSection>
      ) : null}
      {insight.rebasePending ? (
        <CardSection title="Instructions">
          <Text size="footnote" tone="secondary">{tr("Codync's instructions have changed and wait for a rebase")}</Text>
        </CardSection>
      ) : null}
      {insight.series.length ? (
        <CardSection title="This session">
          <Text size="footnote" tone="secondary" tabular>
            {insight.series.map((point) => `${contextPercent(point)}%`).join(' · ')}
          </Text>
        </CardSection>
      ) : null}
      {insight.events.length ? (
        <CardSection title="Window">
          {insight.events.map((event) => (
            <Text key={`${event.at}-${event.kind}`} size="footnote" tone="text">{event.kind}</Text>
          ))}
        </CardSection>
      ) : null}
      {insight.files.length ? (
        <CardSection title="Files">
          {insight.files.map((file) => (
            <HStack key={file.path} gap={8}>
              <Text size="footnote" tone="text" grow truncate>{file.path}</Text>
              <Text size="caption" tone="secondary" tabular>{`+${file.added} −${file.removed}`}</Text>
            </HStack>
          ))}
        </CardSection>
      ) : null}
      {insight.commands.length ? (
        <CardSection title="Commands">
          {insight.commands.map((command) => (
            <Text key={`${command.at}-${command.command ?? command.title ?? ''}`} size="footnote" tone="text" lines={2}>
              {command.command ?? command.title ?? tr('Command')}
            </Text>
          ))}
        </CardSection>
      ) : null}
      {!threadId && insight.family.length > 1 ? (
        <CardSection title="Family">
          {insight.family.map((row) => (
            <HStack key={row.id} gap={8}>
              <Text size="footnote" tone="text" grow truncate>{row.name ?? row.id}</Text>
              {row.context ? <Text size="caption" tone="secondary" tabular>{fill(tr('{percent}% full'), { percent: String(contextPercent(row.context)) })}</Text> : null}
            </HStack>
          ))}
        </CardSection>
      ) : null}
    </>
  )
}
