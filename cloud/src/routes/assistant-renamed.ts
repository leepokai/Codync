// `send_message` was `message_bot` (`botId`, `message`) before 2.65.0. The cloud, each computer and each assistant's saved
// tool list are updated at different times, so both names work here, though only the new one is listed:
// - an assistant that saved the tool list before the rename still calls the old name (`current`);
// - a computer whose Codync is older than the rename only knows the old name (`forOldHost`).

export const SEND = "send_message";
const MESSAGE_BOT = "message_bot";

export type Call = { tool: string; args: Record<string, unknown> };

/** An assistant's call under the tool's name now. */
export function current(tool: unknown, args: Record<string, unknown>): { tool: unknown; args: Record<string, unknown> } {
  if (tool !== MESSAGE_BOT) return { tool, args };
  const { botId, message, ...rest } = args;
  return { tool: SEND, args: { ...rest, to: typeof botId === "string" ? `bot:${botId.trim()}` : botId, text: message } };
}

/** The call as a computer from before the rename takes it; `null` when the tool wasn't renamed or it names no agent
 * such a computer could write to. */
export function forOldHost(tool: string, args: Record<string, unknown>): Call | null {
  const { to, text, ...rest } = args;
  if (tool !== SEND || typeof to !== "string" || !to.startsWith("bot:")) return null;
  return { tool: MESSAGE_BOT, args: { ...rest, botId: to.slice("bot:".length), message: text } };
}
