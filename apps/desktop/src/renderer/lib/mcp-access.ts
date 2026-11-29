// The outside apps a computer lets drive its work over MCP, as the host lists them (`mcpClients`): docs/features/mcp-access.md.

import type { AccessLevel } from '@shared/network'
import { accessLevels } from './access-rules.ts'

/** An app's level is its row in the computer's access rules (`app:<id>`), on the one scale. */
export type McpLevel = AccessLevel

export const mcpLevels: { id: McpLevel; label: string }[] = accessLevels

/** What an app may run besides threads: the host's `runs` switch (routines and workflows, which also take Allow). */
export const mcpRuns: { id: 'threads' | 'runs'; label: string }[] = [
  { id: 'threads', label: 'Threads only' },
  { id: 'runs', label: 'Threads, routines and workflows' },
]

export interface McpClient {
  id: string
  label: string
  access: McpLevel
  /** It may run routines and workflows (with Full access); false from a host before the switch. */
  runs: boolean
  createdAt: number
  expiresAt: number
  revokedAt: number | null
}

export interface McpAccess {
  clients: McpClient[]
}

/** The list as the host sends it; an app it can't read is left out, never the whole list. */
export function readMcpAccess(raw: unknown): McpAccess {
  const v = (raw ?? {}) as { clients?: unknown[] }
  const level = (l: unknown, fallback: McpLevel): McpLevel => (mcpLevels.some((x) => x.id === l) ? (l as McpLevel) : fallback)
  const clients = (v.clients ?? []).flatMap((c): McpClient[] => {
    const x = c as Partial<McpClient>
    if (typeof x.id !== 'string' || typeof x.label !== 'string') return []
    return [{
      // A level this app doesn't know reads as deny, never wider than it is.
      id: x.id, label: x.label, access: level(x.access, 'deny'), runs: x.runs === true,
      createdAt: x.createdAt ?? 0, expiresAt: x.expiresAt ?? 0, revokedAt: x.revokedAt ?? null,
    }]
  })
  return { clients }
}

/** The apps still let in, newest first. */
export function activeClients(access: McpAccess): McpClient[] {
  return access.clients.filter((c) => c.revokedAt == null).sort((a, b) => b.createdAt - a.createdAt)
}

/** How many whole days are left, 0 once it expired. */
export function daysLeft(client: McpClient, now = Date.now()): number {
  return Math.max(0, Math.ceil((client.expiresAt - now) / 86_400_000))
}

/** The line under an app: until when it works. */
export function clientDetail(client: McpClient, tr: (text: string) => string, now = Date.now()): string {
  const left = daysLeft(client, now)
  if (left === 0) return tr('Expired')
  return tr('Expires in {count} days').replace('{count}', String(left))
}
