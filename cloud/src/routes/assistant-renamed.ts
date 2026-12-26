// `send_message` was two tools before 2.66.0: `message_bot` (`botId`, `message`) and `thread_send` (`botId`, `taskId`,
// `message`, `mode`), which gave a thread's work new words as `thread_update` does now. The cloud, each computer and each
// assistant's saved tool list are updated at different times, so the old names work here too, though only the new ones
// are listed:
// - an assistant that saved the tool list before the rename still calls an old name: `message_bot` is translated here
//   (`current`), and `thread_send` goes on as it is, which every computer takes;
// - a computer whose Codync is older than the rename only knows the old names (`forOldHost`).

export const SEND = "send_message";
const UPDATE = "thread_update";
const MESSAGE_BOT = "message_bot";
/** Taken from saved tool lists, never listed. */
export const THREAD_SEND = "thread_send";
/** What only a thread takes: an older computer's `message_bot` would run the request without a word about them. */
const THREAD_ONLY = ["clientRequestId", "accessLimit"];

export type Call = { tool: string; args: Record<string, unknown> };

/** An assistant's call under the tool's name now. */
export function current(tool: unknown, args: Record<string, unknown>): { tool: unknown; args: Record<string, unknown> } {
  if (tool !== MESSAGE_BOT) return { tool, args };
  const { botId, message, ...rest } = args;
  return { tool: SEND, args: { ...rest, to: typeof botId === "string" ? `bot:${botId.trim()}` : botId, text: message } };
}

/** The call as a computer from before the rename takes it (`null`: the tool wasn't renamed, or it names nobody such a
 * computer could write to), or why it isn't sent. */
export function forOldHost(tool: string, args: Record<string, unknown>): Call | { refused: string } | null {
  if (tool === UPDATE) {
    const { text, title, ...rest } = args;
    if (title != null) return { refused: "that computer's Codync is older and can't rename a thread for you: leave title out" };
    return { tool: THREAD_SEND, args: { ...rest, message: text, mode: "steer" } };
  }
  const { to, text, ...rest } = args;
  if (tool !== SEND || typeof to !== "string") return null;
  // Its only way to a thread is into the thread's work, which a question must not change.
  if (to.startsWith("thread:")) {
    return {
      refused:
        "that computer's Codync is older, and a thread there can't be asked something beside its work: read it with " +
        "thread_read, or give a thread you started new words with thread_update",
    };
  }
  if (!to.startsWith("bot:")) return null;
  if (THREAD_ONLY.some((option) => rest[option] != null)) {
    return { refused: "clientRequestId and accessLimit are only for a thread: leave them out for a bot" };
  }
  return { tool: MESSAGE_BOT, args: { ...rest, botId: to.slice("bot:".length), message: text } };
}
