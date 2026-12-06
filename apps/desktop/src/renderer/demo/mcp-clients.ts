import type { McpClient } from '../lib/mcp-access'
import { demoOnly } from './notice'

// The apps that may drive the demo Mac's threads over MCP (Settings → Computers → MCP access): one app let in,
// whose level and renewal change in memory. A new app would get a token to paste somewhere real: the notice instead.

const DAY = 86_400_000

export class DemoMcpClients {
  private clients: McpClient[]

  constructor(now = Date.now()) {
    this.clients = [{ id: 'raycast', label: 'Raycast', access: 'read', runs: false, createdAt: now - 9 * DAY, expiresAt: now + 21 * DAY, revokedAt: null }]
  }

  /** The `mcpClient*` methods; null for any other. */
  call(method: string, b: Record<string, unknown>): object | null {
    switch (method) {
      case 'mcpClients':
        return { clients: this.clients }
      case 'mcpClientUpdate':
        this.clients = this.clients.map((c) => (c.id === b.id ? updated(c, b) : c))
        return {}
      case 'mcpClientRevoke':
        this.clients = this.clients.map((c) => (c.id === b.id ? { ...c, revokedAt: Date.now() } : c))
        return {}
      case 'mcpClientCreate':
        return demoOnly()
      default:
        return null
    }
  }
}

function updated(c: McpClient, b: Record<string, unknown>): McpClient {
  return {
    ...c,
    ...(typeof b.access === 'string' ? { access: b.access as McpClient['access'] } : {}),
    ...(typeof b.runs === 'boolean' ? { runs: b.runs } : {}),
    ...(b.renew === true ? { expiresAt: Date.now() + 30 * DAY } : {}),
  }
}
