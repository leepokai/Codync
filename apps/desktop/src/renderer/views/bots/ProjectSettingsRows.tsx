import type { Bot, ProjectSettings, ProjectSettingsFile } from '@shared/models'
import { fill } from '@shared/fill'
import { AgentIcon } from '../../components/AgentIcon'
import { HStack, IconSlot, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useTr } from '../../lib/use-language'
import { useStore } from '../../store/context'
import { lastPathComponent } from './drafts'
import { SwitchRow } from './parts'
import { serverLines, statusLabel } from './project-settings'

/** Workspace › Project agent settings, under Projects: whether the chat uses the default project's agent files (saved
 * at once, not with the form), and each file with its agent and how it reaches the chat. */
export function ProjectSettingsRows({ bot, settings }: { bot: Bot; settings: ProjectSettings }) {
  const tr = useTr()
  const store = useStore()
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
      {settings.files.map((file) => <ProjectFileRow key={`${file.agent}:${file.path}`} file={file} />)}
    </VStack>
  )
}

/** One of the project's agent files: its path and agent, its status, and for `.mcp.json` its servers or why it
 * couldn't be read. */
function ProjectFileRow({ file }: { file: ProjectSettingsFile }) {
  const tr = useTr()
  const store = useStore()
  const status = statusLabel(file)
  return (
    <HStack gap={8} align="flex-start" className="fade-in">
      <IconSlot width={18} tone="secondary"><AgentIcon registry={store.agentRegistry(file.agent)} size={14} /></IconSlot>
      <VStack gap={2} align="flex-start" grow shrink>
        <HStack gap={6}>
          <Text mono truncate title={file.path}>{file.path}</Text>
          <Text size="caption" tone="secondary" truncate>{store.backendName(file.agent)}</Text>
        </HStack>
        {status.label ? (
          <Text size="caption" tone={file.status === 'untrusted' || file.status === 'failed' ? 'attention' : 'secondary'}>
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
    </HStack>
  )
}
