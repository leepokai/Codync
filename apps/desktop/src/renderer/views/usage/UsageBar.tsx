import { remainingPercent } from '@shared/models'
import { ProgressBar } from '../../components/Controls'
import { usageColorCSS } from './usage-model'
import './usage.css'

/**
 * A capsule filled to the remaining share: >50% theme green, <=50% warning, <=20% danger.
 */
export function UsageBar({ percent }: { percent: number }) {
  const remaining = remainingPercent(percent)
  return (
    <ProgressBar
      value={remaining <= 0 ? 0 : Math.min(1, Math.max(0.02, remaining / 100))}
      label={`${Math.round(remaining)}% left`}
      fill={usageColorCSS(percent)}
      className="usage-bar"
    />
  )
}
