import { ProgressBar } from '../../components/Controls'
import './usage.css'

/**
 * A capsule filled to the remaining share (KD finalized 3-color thresholds):
 * >50% green (#22c55e), <=50% yellow (var(--warning)), <=20% red (var(--danger)).
 */
export function UsageBar({ percent }: { percent: number; tint?: string }) {
  const remaining = Math.min(100, Math.max(0, 100 - percent))
  const fill =
    remaining <= 20
      ? 'var(--danger)'
      : remaining <= 50
        ? 'var(--warning)'
        : '#22c55e'
  return (
    <ProgressBar
      value={remaining <= 0 ? 0 : Math.min(1, Math.max(0.02, remaining / 100))}
      label={`${Math.round(remaining)}% left`}
      fill={fill}
      className="usage-bar"
    />
  )
}
