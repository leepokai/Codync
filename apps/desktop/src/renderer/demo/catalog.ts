import type { CallError } from '@shared/ipc'
import type { ConnectorDetails, InstalledConnector, InstalledSkill, MarketConnector, MarketSkill } from '../views/marketplace/market-models'

// The demo Mac's Marketplace: the connectors and skills it has, and a few of the registries' to browse. Installing,
// removing or signing in shows the demo notice (fake-host.ts).

const remote = (url: string) => [{ id: 'remote', kind: 'remote', label: `Remote · ${new URL(url).host}`, inputs: [] }]
const npm = (label: string, inputs: MarketConnector['options'][number]['inputs'] = []) => [{ id: 'npm', kind: 'npm', label, inputs }]

const installedConnectors: InstalledConnector[] = [
  { id: 'github', name: 'GitHub', description: 'Issues, pull requests and code search', registryName: 'io.github.github/github-mcp-server', kind: 'remote', url: 'https://api.githubcopilot.com/mcp/', keys: [], auth: 'signedIn' },
  { id: 'postgres', name: 'Postgres', description: 'Read-only queries against the pace database', kind: 'local', command: 'npx -y @modelcontextprotocol/server-postgres', keys: ['DATABASE_URL'] },
]

const marketConnectors: MarketConnector[] = [
  { name: 'io.github.github/github-mcp-server', title: 'GitHub', description: 'Issues, pull requests and code search', website: 'https://github.com', options: remote('https://api.githubcopilot.com/mcp/') },
  { name: 'com.linear/linear', title: 'Linear', description: 'Find, create and update issues and projects', website: 'https://linear.app', options: remote('https://mcp.linear.app/mcp') },
  { name: 'com.notion/notion', title: 'Notion', description: 'Search and edit pages and databases', website: 'https://notion.so', options: remote('https://mcp.notion.com/mcp') },
  { name: 'com.sentry/sentry', title: 'Sentry', description: 'Errors and performance issues, with their stack traces', website: 'https://sentry.io', options: remote('https://mcp.sentry.dev/mcp') },
  { name: 'io.modelcontextprotocol/postgres', title: 'Postgres', description: 'Read-only access to a PostgreSQL database', options: npm('npm · @modelcontextprotocol/server-postgres', [{ name: 'DATABASE_URL', secret: true, required: true }]) },
  { name: 'com.microsoft/playwright-mcp', title: 'Playwright', description: 'Drive a browser: open pages, click, fill forms, screenshot', options: npm('npm · @playwright/mcp') },
]

const installedSkills: InstalledSkill[] = [
  { id: 'release', name: 'release', description: 'Cut a release: bump, changelog, tag', source: 'own', path: '/Users/demo/.codync/skills/release' },
  { id: 'webapp-testing', name: 'webapp-testing', description: 'Test a web app in a real browser with Playwright', source: 'webapp-testing', path: '/Users/demo/.codync/skills/webapp-testing' },
]

const marketSkills: MarketSkill[] = [
  { source: 'webapp-testing', installedId: 'webapp-testing', name: 'webapp-testing', description: 'Test a web app in a real browser with Playwright' },
  { source: 'pdf', installedId: 'pdf', name: 'pdf', description: 'Read, fill and merge PDF files' },
  { source: 'xlsx', installedId: 'xlsx', name: 'xlsx', description: 'Build and edit spreadsheets with formulas and charts' },
  { source: 'frontend-design', installedId: 'frontend-design', name: 'frontend-design', description: 'Design distinctive, production-grade web interfaces' },
  { source: 'mcp-builder', installedId: 'mcp-builder', name: 'mcp-builder', description: 'Build an MCP server for an API or service' },
]

/** A skill's `SKILL.md`, as the details sheet shows it. */
const skillMarkdown = (name: string) => `# ${name}\n\nThe instructions a bot follows when this skill fits the task. Install Codync to read and use the real skill.`

/** An installed connector's page: how it is set up and the tools it listed. */
function connectorDetails(id: string): ConnectorDetails {
  const c = installedConnectors.find((i) => i.id === id)
  if (!c) throw { status: 400, message: 'That connector is gone.' } satisfies CallError
  const remote = c.kind === 'remote'
  return {
    id: c.id,
    name: c.name,
    description: c.description,
    source: c.registryName ? 'registry' : remote ? 'remote' : 'local',
    registryName: c.registryName ?? null,
    url: c.url ?? null,
    command: c.command ? c.command.split(' ')[0] : null,
    signIn: remote ? 'oauth' : c.keys.length > 0 ? 'key' : 'none',
    keys: c.keys,
    auth: c.auth ?? 'none',
    needsReconnect: false,
    health: null,
    tools: [{ name: 'search', description: 'Find what you ask for' }],
    toolCount: 1,
    error: null,
  }
}

/** The Marketplace reads; null for any other method. */
export function call(method: string, b: Record<string, unknown>): object | null {
  const str = (k: string) => (typeof b[k] === 'string' ? (b[k] as string) : '')
  switch (method) {
    case 'connectors':
      return { items: installedConnectors }
    case 'connectorDetails':
      return connectorDetails(str('id'))
    case 'marketConnectors': {
      const search = str('search').toLowerCase()
      return { items: marketConnectors.filter((c) => `${c.title} ${c.description ?? ''}`.toLowerCase().includes(search)), nextCursor: null }
    }
    case 'connectorInfo': {
      const found = marketConnectors.find((c) => c.name === str('registryName'))
      if (!found) throw { status: 400, message: 'That connector is gone from the registry.' } satisfies CallError
      return found
    }
    case 'skills':
      return { items: installedSkills }
    case 'marketSkills':
      return { items: marketSkills }
    case 'skillDetails':
      return { markdown: skillMarkdown(str('id') || str('source')) }
    default:
      return null
  }
}
