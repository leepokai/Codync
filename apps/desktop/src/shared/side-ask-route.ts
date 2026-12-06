/**
 * Whether a side question should be retried against this computer after the connected host couldn't answer it.
 * `remote`: the bot is a network member this host doesn't own. `foreignHost`: the chat is on another computer's
 * store (an SSH-managed computer), even though its bot is in `store.bots` there.
 */
export function shouldRetryLocally(
  error: unknown,
  opts: { botId: string; remote: boolean; group: boolean; foreignHost?: boolean },
): boolean {
  if (!opts.remote && !opts.group && !opts.foreignHost) return false
  const status = typeof error === 'object' && error !== null && 'status' in error ? (error as { status?: unknown }).status : null
  if (status === 404) return true
  const message = error instanceof Error ? error.message : String(error)
  return /unsupported.host|unknown method|method not found|side question needs a tool-free endpoint|Claude Code or CodeBuddy/i.test(message)
}

/** A side question asked from the app never writes to the main chat; only the endpoint and snapshot change. */
export function sideAskFallbackBody(botId: string, question: string, context: readonly { who: string; text: string }[], history: readonly { question: string; answer: string }[]) {
  return { botId, question, context: [...context], history: [...history] }
}
