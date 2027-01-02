import type { IncomingMessage, ServerResponse } from 'node:http'

/** Answers `req`, whose body is `raw`, as a remote MCP server (streamable HTTP, JSON replies) with one tool, `e2e_lookup`. */
export function answerMcp(req: IncomingMessage, raw: string, res: ServerResponse) {
  if (req.method !== 'POST') return res.writeHead(405).end()
  const { id, method } = JSON.parse(raw) as { id?: number; method: string }
  if (id === undefined) return res.writeHead(202).end()
  const results: Record<string, unknown> = {
    initialize: { protocolVersion: '2025-06-18', capabilities: { tools: {} }, serverInfo: { name: 'e2e', version: '1' } },
    'tools/list': { tools: [{ name: 'e2e_lookup', description: 'Looks something up.', inputSchema: { type: 'object' } }] },
  }
  const answer = method in results ? { result: results[method] } : { error: { code: -32601, message: 'unknown method' } }
  return res.writeHead(200, { 'content-type': 'application/json' }).end(JSON.stringify({ jsonrpc: '2.0', id, ...answer }))
}
