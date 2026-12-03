import { useState } from 'react'
import type { Bot, ProjectSettings, ProjectSettingsFile } from '@shared/models'
import { fill } from '@shared/fill'
import { AgentIcon } from '../../components/AgentIcon'
import { Disclosure, SearchField } from '../../components/Controls'
import { HStack, IconSlot, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { lastPathComponent } from './drafts'
import { SwitchRow } from './parts'
import { activeFilter, fileName, offersFilter, projectFileGroups, serverLines, statusLabel, type ProjectFileGroup } from './project-settings'

/** Workspace › Project agent settings, under Projects: whether the chat uses the default project's agent files (saved
 * at once, not with the form), and the files by agent and category, each group folded until opened (or with a
 * problem), with a filter past a few. */
export function ProjectSettingsRows({ bot, settings }: { bot: Bot; settings: ProjectSettings }) {
  const tr = useTr()
  const store = useStore()
  const [filter, setFilter] = useState('')
  // The user's own folds by group id, kept while a filter hides the group.
  const [folds, setFolds] = useState<Record<string, boolean>>({})
  const query = activeFilter(settings, filter)
  const groups = projectFileGroups(settings, query)
  const agents = [...new Set(groups.map((g) => g.agent))]
  return (
    <VStack gap={10}>
      <Text size="headline">{tr('Project agent settings')}</Text>
      <SwitchRow
        title="Use the project's agent settings in the chat"
        detail={fill(tr('From {name}'), { name: lastPathComponent(settings.project) })}
        on={settings.state === 'on'}
        onChange={(on) => store.setProjectSettings(bot, on)}
      />
      <Text size="caption" tone="secondary">{tr("Live links: edits in the project apply here. Off removes the links; the project's files stay.")}</Text>
      {offersFilter(settings) ? <SearchField value={filter} onChange={setFilter} prompt="Filter files" /> : null}
      {agents.map((agent) => (
        <VStack key={agent} gap={8}>
          <HStack gap={6}>
            <IconSlot width={18} tone="secondary"><AgentIcon registry={store.agentRegistry(agent)} size={14} /></IconSlot>
            <Text size="caption" tone="secondary" weight="medium" truncate>{store.backendName(agent)}</Text>
          </HStack>
          {groups.filter((g) => g.agent === agent).map((group) => {
            const expanded = !!query || (folds[group.id] ?? group.problem)
            return <ProjectFileGroupRows key={group.id} group={group} expanded={expanded} onToggle={() => setFolds({ ...folds, [group.id]: !expanded })} />
          })}
        </VStack>
      ))}
      {query && !groups.length ? <Text size="caption" tone="secondary">{tr('No files match')}</Text> : null}
    </VStack>
  )
}

/** One agent's files of one category: a heading with its count and a summary of their statuses that folds them
 * (open from the start when one has a problem, and while filtering). */
function ProjectFileGroupRows({ group, expanded, onToggle }: { group: ProjectFileGroup; expanded: boolean; onToggle: () => void }) {
  const tr = useTr()
  const summary = group.summary.map((s) => fill(tr(s.phrase), { count: String(s.count) })).join(' · ')
  return (
    <Disclosure
      expanded={expanded}
      onToggle={onToggle}
      label={
        <HStack gap={6}>
          <Text>{tr(group.title)}</Text>
          <Text size="caption" tone="secondary" tabular>{group.files.length}</Text>
        </HStack>
      }
      accessory={<Text size="caption" tone={group.problem ? 'attention' : 'secondary'} truncate>{summary}</Text>}
    >
      {group.files.map((file) => <ProjectFileRow key={file.path} file={file} />)}
    </Disclosure>
  )
}

/** One of the project's agent files by its name in its group (its path on hover): its status, and for `.mcp.json` its
 * servers or why it couldn't be read. */
function ProjectFileRow({ file }: { file: ProjectSettingsFile }) {
  const tr = useTr()
  const status = statusLabel(file)
  return (
    <VStack gap={2} align="stretch" className="project-file-row">
      <Text mono truncate title={file.path}>{fileName(file)}</Text>
      {status.label ? (
        <Text size="caption" tone={file.status === 'untrusted' || file.status === 'failed' ? 'attention' : 'secondary'} truncate>
          {file.at ? `${tr(status.label)} · ${file.at}` : tr(status.label)}
        </Text>
      ) : null}
      {status.fix ? <Text size="caption" tone="secondary">{tr(status.fix)}</Text> : null}
      {serverLines(file).map((s) => (
        <Text key={s.name} size="caption" tone="secondary" mono truncate>
          {s.as ? `${s.name} · ${fill(tr('runs as {name}'), { name: s.as })}` : s.name}
        </Text>
      ))}
      {file.error ? <Text size="caption" tone="danger">{file.error}</Text> : null}
    </VStack>
  )
}
