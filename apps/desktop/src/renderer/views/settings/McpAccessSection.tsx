import { useCallback, useEffect, useMemo, useState } from 'react'
import { HostError, type HostClient } from '../../client/host-client'
import { CardSection, ChoicePicker, IconButton, ValueRow } from '../../components/Controls'
import { Dialog, DialogField } from '../../components/Overlay'
import { HStack, VStack } from '../../components/Stack'
import { Text } from '../../components/Text'
import { activeClients, clientDetail, mcpLevels, mcpRuns, readMcpAccess, type McpAccess, type McpClient, type McpLevel } from '../../lib/mcp-access'
import { newestRead, serially } from '../../lib/latest-only'
import { useModel } from '../../lib/observable'
import { useTr } from '../../lib/use-language'
import type { BotStore } from '../../store/bot-store'
import { errorText, liveClient } from './parts'

/** The outside apps (coding agents, assistants) that may drive this computer's threads over MCP, and how far. */
export function McpAccessSection({ store }: { store: BotStore }) {
  const tr = useTr()
  useModel(store)
  // `null` while loading, or on a host from before MCP access, which shows nothing.
  const [access, setAccess] = useState<McpAccess | null>(null)
  const [naming, setNaming] = useState<string | null>(null)
  // The command with a new app's token, shown this once (kept on the store, past this page).
  const command = store.mcpCommand
  const [confirmRevoke, setConfirmRevoke] = useState<McpClient | null>(null)
  const online = store.connection.kind === 'online'

  // Only the newest read shows: a refresh from before a revoke that answers after it never brings the app back.
  const read = useMemo(() => newestRead((client: HostClient) => client.call('mcpClients')), [])
  const load = useCallback(async () => {
    const client = liveClient(store)
    if (!client) return
    try {
      const raw = await read(client)
      if (raw !== undefined) setAccess(readMcpAccess(raw))
    } catch (e) {
      // A host from before MCP access shows nothing; any other failure keeps what showed and says why.
      if (e instanceof HostError && e.message === 'unknown method') setAccess(null)
      else store.setError(errorText(e))
    }
  }, [store, read])
  useEffect(() => void load(), [load, online])

  // One change at a time, in the order they were made: two quick picks never reach the host the other way round.
  const run = useMemo(() => serially(async (method: string, body: Record<string, unknown>) => {
    try {
      const answer = await (await store.ready()).call<{ command?: string }>(method, body)
      if (answer?.command) store.setMcpCommand(answer.command)
    } catch (e) {
      store.setError(errorText(e))
    }
    await load()
  }), [store, load])

  if (!access) return null
  const levelOptions = mcpLevels.map((l) => ({ id: l.id, label: tr(l.label) }))
  const runsOptions = mcpRuns.map((r) => ({ id: r.id, label: tr(r.label) }))
  const clients = activeClients(access)
  const create = () => {
    const label = (naming ?? '').trim()
    // What a new app may do is the host's default.
    if (label) void run('mcpClientCreate', { label })
  }

  return (
    <>
      <CardSection
        title={tr('MCP access')}
        accessory={<IconButton title="Give an app access" icon="plus" onClick={() => setNaming('')} />}
        footer={tr('Approvals are never answered through MCP: every request still comes to your devices.')}
      >
        {[
          <ValueRow key="max" label="Most an app may do" detail="An app given more acts as if given this.">
            <ChoicePicker selection={access.levels.max} options={levelOptions} onChange={(max) => void run('setMcpAccess', { max })} />
          </ValueRow>,
          <ValueRow key="local" label="Sessions on this computer" detail="Coding agents here without a token. Any program of yours can act as one.">
            <ChoicePicker selection={access.levels.local} options={levelOptions} onChange={(local) => void run('setMcpAccess', { local })} />
          </ValueRow>,
          <ValueRow key="cloud" label="Cloud assistants" detail="ChatGPT or Claude through your Codync account. Codync's cloud can read these calls.">
            <ChoicePicker selection={access.levels.cloud} options={levelOptions} onChange={(cloud) => void run('setMcpAccess', { cloud })} />
          </ValueRow>,
          ...clients.map((client) => (
            <HStack key={client.id} gap={8} className="settings-row settings-appear">
              <VStack grow className="settings-stack">
                <span>{client.label}</span>
                <Text size="caption" tone="tertiary">{clientDetail(client, tr)}</Text>
              </VStack>
              <ChoicePicker selection={client.runs ? 'runs' : 'threads'} options={runsOptions} onChange={(r) => void run('mcpClientUpdate', { id: client.id, runs: r === 'runs' })} />
              <ChoicePicker selection={client.access} options={levelOptions} onChange={(level: McpLevel) => void run('mcpClientUpdate', { id: client.id, access: level })} />
              <IconButton title="Renew for 30 days" icon="arrow.clockwise" onClick={() => void run('mcpClientUpdate', { id: client.id, renew: true })} />
              <IconButton title="Revoke access" icon="xmark.circle" onClick={() => setConfirmRevoke(client)} />
            </HStack>
          )),
        ]}
      </CardSection>
      <Dialog
        open={naming !== null}
        title={tr('Give an app access')}
        message={tr('It starts at Auto on any bot, for 30 days. You can change it after.')}
        actions={[{ title: 'Create', disabled: !(naming ?? '').trim(), action: create }]}
        onClose={() => setNaming(null)}
      >
        <DialogField value={naming ?? ''} onChange={setNaming} onSubmit={() => { create(); setNaming(null) }} placeholder={tr('Name')} label={tr('Name')} />
      </Dialog>
      <Dialog
        open={command !== null}
        title={tr('Copy its token now')}
        message={tr("It isn't shown again. Anyone with it can act as this app: keep it out of chats and repositories.")}
        actions={command ? [{ title: 'Copy', action: () => void navigator.clipboard.writeText(command) }] : []}
        cancel="Done"
        onClose={() => store.setMcpCommand(null)}
      >
        <Text as="div" size="caption" mono className="settings-token">{command ?? ''}</Text>
      </Dialog>
      <Dialog
        open={confirmRevoke !== null}
        title={tr('Revoke {name}?').replaceAll('{name}', confirmRevoke?.label ?? '')}
        message={tr('Its token stops working right away.')}
        actions={confirmRevoke ? [{ title: 'Revoke access', destructive: true, action: () => void run('mcpClientRevoke', { id: confirmRevoke.id }) }] : []}
        onClose={() => setConfirmRevoke(null)}
      />
    </>
  )
}
