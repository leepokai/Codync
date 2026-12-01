import { useState } from 'react'
import { Button, CardSection } from '../../components/Controls'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { useModel } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import { exportBots, type ExportResult } from '../../store/bot-import'
import { useApp } from '../../store/context'
import { ImportBotsSheet } from '../bots/ImportBotsView'
import { errorText } from './parts'

/** This computer's bots to and from a file: Import opens the import sheet, Export writes every bot and group chat to a .zip
 * another computer imports. Both work on files of this computer, so they need its host running. */
export function BotTransferSection() {
  const tr = useTr()
  const app = useApp()
  const local = useModel(app.local)
  const [importing, setImporting] = useState(false)
  const [busy, setBusy] = useState(false)
  const [done, setDone] = useState<ExportResult | null>(null)
  if (!local || local.connection.kind !== 'online') return null
  const runExport = () => {
    setBusy(true)
    setDone(null)
    exportBots(local)
      .then(setDone, (e: unknown) => app.setError(errorText(e)))
      .finally(() => setBusy(false))
  }
  const footer = done
    ? [tr('Exported {bots} bots and {groups} group chats to {path}').replace('{bots}', String(done.bots)).replace('{groups}', String(done.groups)).replace('{path}', () => done.path), ...done.warnings].join('\n')
    : 'Chats, connectors, keys and workspace files stay on this computer.'
  return (
    <>
      <CardSection title="Bots" footer={footer}>
        <HStack gap={8} className="settings-row">
          <VStack grow className="settings-stack">
            <Text>{tr('Import bots')}</Text>
            <Text size="caption" tone="secondary">{tr('From a Codync export, or agents exported from Grok Bot.')}</Text>
          </VStack>
          <Button kind="secondary" onClick={() => setImporting(true)}>Import…</Button>
        </HStack>
        {local.hello?.botExport ? (
          <HStack gap={8} className="settings-row">
            <VStack grow className="settings-stack">
              <Text>{tr('Export bots')}</Text>
              <Text size="caption" tone="secondary">{tr('Every bot and group chat with its instructions, skills, routines and memories, in one .zip file.')}</Text>
            </VStack>
            <Button kind="secondary" onClick={runExport} disabled={busy}>{busy ? 'Exporting…' : 'Export…'}</Button>
          </HStack>
        ) : null}
      </CardSection>
      <ImportBotsSheet store={local} open={importing} onClose={() => setImporting(false)} />
    </>
  )
}
