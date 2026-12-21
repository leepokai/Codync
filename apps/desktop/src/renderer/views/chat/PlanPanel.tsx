import { useEffect } from 'react'
import { isNoPlanYet } from '@shared/plans'
import type { WorkTask } from '@shared/work'
import { DropdownMenu, Spinner } from '../../components/Controls'
import { Icon } from '../../components/Icon'
import type { MenuItem } from '../../components/Menu'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useFetched } from '../../lib/use-fetched'
import { useTr } from '../../lib/use-language'
import { analytics } from '../../store/analytics'
import { useStore } from '../../store/context'
import { relativeTime } from './chat-items'
import { MarkdownText } from './Markdown'

/** The panel's Plan tab, beside a plan thread: its view in the chooser, and what the thread's header button opens. */
export const PLAN_VIEW = { id: 'plan', label: 'Plan', icon: 'doc.text', key: 'p' }

/**
 * Plan thread `task`'s plan as rendered Markdown (`readPlan`): the latest, or `version` once one was picked (a `Plan
 * saved` row, or the version menu, which lists every version, newest first). A spinner while it loads, "No plan saved
 * yet" before the first save, an error line when it can't be read.
 */
export function PlanPanel({ botId, task, version, pick }: { botId: string; task: WorkTask; version: number | null; pick: (version: number | null) => void }) {
  const tr = useTr()
  const latest = task.planDoc?.version ?? null
  if (latest === null) return <Text as="div" size="footnote" tone="tertiary" className="plan-panel-note tw:text-center tw:py-6 tw:px-4">{tr('No plan saved yet')}</Text>
  // Read again for each version shown, and as a newer one is saved.
  return <PlanBody key={`${version ?? 'latest'}/${latest}`} botId={botId} taskId={task.id} version={version} latest={latest} pick={pick} />
}

function PlanBody({ botId, taskId, version, latest, pick }: { botId: string; taskId: string; version: number | null; latest: number; pick: (version: number | null) => void }) {
  const tr = useTr()
  const store = useStore()
  const { fetched, error } = useFetched(() => store.readPlan(botId, taskId, version ?? undefined), [store, botId, taskId, version])
  useEffect(() => {
    if (fetched) analytics.track({ event: 'plan_viewed', version: fetched.version })
  }, [fetched])
  if (error !== null && !fetched) {
    return isNoPlanYet(error)
      ? <Text as="div" size="footnote" tone="tertiary" className="plan-panel-note tw:text-center tw:py-6 tw:px-4">{tr('No plan saved yet')}</Text>
      : <Text as="div" size="footnote" tone="danger" className="plan-panel-note tw:text-center tw:py-6 tw:px-4" role="alert">{error}</Text>
  }
  if (!fetched) return <div className="plan-panel-note tw:text-center tw:py-6 tw:px-4" aria-label={tr('Loading')}><Spinner /></div>
  const versions = (): MenuItem[] => fetched.versions.map((v) => ({
    title: `v${v.version} · ${v.title}`, verbatim: true, detail: relativeTime.separator(v.savedAt, tr),
    selected: v.version === fetched.version, action: () => pick(v.version === latest ? null : v.version),
  }))
  return (
    <VStack gap={14} className="plan-panel tw:[padding:12px_16px_24px] tw:min-w-0 fade-in" data-plan-version={fetched.version}>
      <HStack gap={8}>
        <VStack gap={2} grow shrink>
          <Text size="headline" weight="semibold" tone="text" truncate>{fetched.title || tr('Plan')}</Text>
          <Text size="caption" tone="tertiary">{`${tr('Saved')} ${relativeTime.separator(fetched.savedAt, tr)}`}</Text>
        </VStack>
        <DropdownMenu items={versions} title={tr('Versions')} className="thread-option tw:[flex:0_1_auto] tw:min-w-0 tw:flex tw:items-center tw:gap-1.5 tw:py-1 tw:px-2 tw:[border-radius:var(--radius-s)] tw:text-secondary tw:[transition:background-color_var(--hover)] tw:[&_>_:not(.truncate)]:flex-none" disabled={fetched.versions.length < 2}>
          <Text size="caption" tone="secondary" tabular>{`v${fetched.version}`}</Text>
          {fetched.versions.length < 2 ? null : <Icon name="chevron.down" size={8} color="var(--tertiary)" />}
        </DropdownMenu>
      </HStack>
      <MarkdownText text={fetched.text} findable />
    </VStack>
  )
}

