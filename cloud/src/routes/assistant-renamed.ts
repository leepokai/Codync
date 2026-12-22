// `send_message` was two tools before 2.65.0: `message_bot` (`botId`, `message`) and `thread_send` (`botId`, `taskId`,
// `message`, `mode`). The cloud, each computer and each assistant's saved tool list are updated at different times, so the
// old names work here too, though only the new one is listed:
// - an assistant that saved the tool list before the rename still calls an old name: `message_bot` is translated here
//   (`current`), and `thread_send` goes on as it is, which every computer takes;
// - a computer whose Codync is older than the rename only knows the old names (`forOldHost`, `threadForOldHost`).

import type { Answer } from "../host-calls";

export const SEND = "send_message";
const MESSAGE_BOT = "message_bot";
/** Taken from saved tool lists, never listed. */
export const THREAD_SEND = "thread_send";
/** What only a thread takes: an older computer's `message_bot` would run the request without a word about them. */
const THREAD_ONLY = ["now", "intent", "clientRequestId", "accessLimit"];
/** Pages of 50 threads looked through for one on an older computer. */
const PAGES = 5;

export type Call = { tool: string; args: Record<string, unknown> };

/** An assistant's call under the tool's name now. */
export function current(tool: unknown, args: Record<string, unknown>): { tool: unknown; args: Record<string, unknown> } {
  if (tool !== MESSAGE_BOT) return { tool, args };
  const { botId, message, ...rest } = args;
  return { tool: SEND, args: { ...rest, to: typeof botId === "string" ? `bot:${botId.trim()}` : botId, text: message } };
}

/** The call as a computer from before the rename takes it (`null`: the tool wasn't renamed, or it names no agent such a
 * computer could write to), or why it isn't sent, as a newer computer refuses it. */
export function forOldHost(tool: string, args: Record<string, unknown>): Call | { refused: string } | null {
  const { to, text, ...rest } = args;
  if (tool !== SEND || typeof to !== "string" || !to.startsWith("bot:")) return null;
  if (THREAD_ONLY.some((option) => rest[option] != null)) {
    return { refused: "now, intent, clientRequestId and accessLimit are only for a thread: leave them out for a bot" };
  }
  return { tool: MESSAGE_BOT, args: { ...rest, botId: to.slice("bot:".length), message: text } };
}

/** A message to a thread as such a computer takes it (`null`: it isn't one), or why it isn't sent. Its `thread_send` needs
 * the thread's bot, which its `thread_list` names (`call` asks that computer), and started an ended thread again unasked. */
export async function threadForOldHost(
  tool: string,
  args: Record<string, unknown>,
  call: (sent: Call) => Promise<Answer>,
): Promise<Call | { refused: string } | null> {
  const { to, text, now, intent, replyTo, ...rest } = args;
  if (tool !== SEND || typeof to !== "string" || !to.startsWith("thread:")) return null;
  if (replyTo !== undefined) return { refused: "no thread waits for an answer from you: leave replyTo out" };
  const taskId = to.slice("thread:".length);
  let cursor: unknown;
  for (let page = 0; page < PAGES; page++) {
    const listed = await call({ tool: "thread_list", args: { limit: 50, ...(cursor ? { cursor } : {}) } });
    if (!listed.ok) return listed.error?.startsWith("unknown tool") ? null : { refused: listed.error ?? "Refused" };
    const { threads = [], next } = listed.result as { threads?: Record<string, unknown>[]; next?: unknown };
    const thread = threads.find((t) => t.taskId === taskId);
    if (thread) {
      const ended = thread.endedAt != null;
      if (ended && intent !== "resume") {
        return { refused: 'that thread has ended: to have it work again with this message, send it with intent "resume"' };
      }
      if (!ended && intent !== undefined) return { refused: "that thread hasn't ended: leave intent out" };
      return { tool: THREAD_SEND, args: { ...rest, botId: thread.botId, taskId, message: text, ...(now === true ? { mode: "steer" } : {}) } };
    }
    if (!next) break;
    cursor = next;
  }
  return { refused: "no such thread you may see (code: not_found)" };
}
