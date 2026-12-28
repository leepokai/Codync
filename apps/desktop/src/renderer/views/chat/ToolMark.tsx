import type { EntryData } from '@shared/models'
import { Icon } from '../../components/Icon'
import { ServiceLogo } from '../marketplace/pieces'
import { toolSymbol } from './tool-labels.ts'

/** A labeled call's mark: an outside service's logo when the host knows its site, else its kind's symbol; `fallback`
 * for a call the host didn't label (a command, a file, or a host older than labels). */
export function ToolMark({ data, size, fallback }: { data: EntryData; size: number; fallback: string }) {
  const tool = data.tool
  if (tool?.site) return <ServiceLogo site={tool.site} name={tool.server} size={size + 4} />
  return <Icon name={tool ? toolSymbol(tool.icon) : fallback} size={size} color="var(--secondary)" />
}
