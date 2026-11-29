import { PULL_CHECKS, PULL_STATE, pullLabel, type PullRequest } from '@shared/pull-request'
import { Icon } from '../../components/Icon'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { openLink } from '../../store/analytics'
import './pull-chip.css'

/** The pull request a thread is tied to, after its status in the window's bar: its state's symbol, its number and
 * state, and its checks' mark (failing in red). A click opens it in the browser. */
export function PullChip({ pr }: { pr: PullRequest }) {
  const tr = useTr()
  const label = pullLabel(pr, tr)
  const state = PULL_STATE[pr.state]
  const checks = pr.checks ? PULL_CHECKS[pr.checks] : null
  return (
    <button className="pull-chip" data-pr-state={pr.state} title={label} aria-label={label} onClick={() => openLink(pr.url, 'pull_request')}>
      <Icon name={state.icon} size={12} />
      <Text size="callout" tone="secondary" tabular>#{pr.number}</Text>
      <Text size="callout" tone="tertiary">{tr(state.word)}</Text>
      {checks ? <Icon name={checks.icon} size={10} weight="semibold" className={`pull-checks ${pr.checks}`} /> : null}
    </button>
  )
}
