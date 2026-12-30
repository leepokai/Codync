// What a scenario drives one agent's host with (`t` in scenarios.mjs): bots, messages sent and stopped, permission
// cards answered, and the transcript and bot state read back.

import path from "node:path";
import { DatabaseSync } from "node:sqlite";
import { textOf } from "./model.mjs";

// sleep-ok: the interval of the deadline polls below and in check.mjs, and the one window `stop-queued` checks nothing runs in.
export const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const TURN_TIMEOUT_SECONDS = 180;
// An agent's first turn in a check also downloads its registry build (OpenCode's is 118 MB), at GitHub's speed that day.
const INSTALL_TIMEOUT_SECONDS = 900;
// A Stop ends a turn within this, the agent's own process included: past it the host's 15 s CANCEL_GRACE kill is what
// ended the turn, so the agent ignored or lost the cancel.
export const STOP_LIMIT_SECONDS = 8;

/** Throws unless the turn `answer` ended as it should, saying the notices of `entries`. */
export function completed(answer, entries = []) {
  if (answer.status === "completed") return;
  // `send --json` has the turn's own notices, which say why it failed where the caller read no entries.
  const notices = entries.length ? entries.filter((e) => e.kind === "notice").map((e) => e.data.text ?? JSON.stringify(e.data)) : (answer.notices ?? []);
  throw new Error(`the turn ended ${answer.status} (${answer.stopReason}): ${answer.reply || answer.error || ""} ${notices.join(" / ")}`);
}

/** The tools for `backend`'s host: `request` calls it (path, fetch init), `send` runs `codync-host send` on it (args,
 * callback), `asked` holds the mark, model, key (`authorization`) and text (`raw`) of every request the mock, on `url`,
 * saw, and `data` is the host's own folder. */
export function driver({ request, send, asked, backend, mode, home, data, url, model }) {
  const api = async (method, body = {}) => {
    const response = await request(`/api/${method}`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
    const text = await response.text();
    if (!response.ok) throw new Error(`${method}: ${response.status} ${text}`);
    return JSON.parse(text || "null");
  };
  const t = {
    api,
    backend,
    home,
    /** The mock's address, for a bot whose command has the agent speak another wire to it. */
    url,
    /** A real agent's pinned model (accepted.json `model`). */
    model,
    sleep,
    /** Waits until the agent has begun its answer: an agent entry of the bot is in the chat. */
    streaming: (botId) => t.until(async () => (await t.history(botId)).some((e) => e.kind === "agent"), "the answer to stream", 100),
    /** A new bot on the agent, in its asking mode unless `settings` say otherwise. */
    bot: async (settings = {}) => (await api("createBot", { name: "Upstream check", backend, ...(mode ? { mode } : {}), ...settings })).bot,
    history: async (botId) => (await api("history", { botId, limit: 500 })).entries,
    /** Whether a request of `mark`'s turn reached the model. */
    asked: (mark) => asked.some((r) => r.mark === mark),
    requests: (mark) => asked.filter((r) => r.mark === mark),
    /** Every request the model got so far, whatever its mark. */
    everyRequest: () => asked,
    /** Waits until `check` holds, polling every `every` ms, for at most `seconds`. */
    async until(check, what, every = 500, seconds = 60) {
      // sleep-ok: the poll interval of a loop that ends on `check` or its deadline.
      for (const end = Date.now() + seconds * 1000; Date.now() < end; await sleep(every)) if (await check()) return;
      throw new Error(`timed out waiting for ${what}`);
    },
    /** Waits until the user message holding `text` is in the chat. */
    inChat: (botId, text) =>
      t.until(async () => (await t.history(botId)).some((e) => e.kind === "user" && textOf(e.data.text).includes(text)), "the message in the chat", 100),
    /** Waits until the entry `entryId` has `status`. */
    entryStatus: (botId, entryId, status, what) => t.until(async () => (await t.history(botId)).find((e) => e.id === entryId)?.data.status === status, what),
    /** `text` sent with `codync-host send --wait`: `done` is its JSON answer once the turn ends, `endedAt` when that was. */
    send(botId, text, timeout = TURN_TIMEOUT_SECONDS) {
      const done = new Promise((resolve) => {
        send(["--bot", botId, "--wait", "--timeout", String(timeout), "--json", text], (stdout) =>
          resolve({ ...JSON.parse(stdout || "{}"), endedAt: Date.now() }),
        );
      });
      return { done };
    },
    /** Has the agent downloaded and answering, so no scenario's time limit counts its download. */
    async installed() {
      const bot = await t.bot();
      const answer = await t.send(bot.id, "CODYNC-WARM: hello", INSTALL_TIMEOUT_SECONDS).done;
      try {
        completed(answer, await t.history(bot.id));
      } catch (error) {
        throw new Error(`${backend} didn't answer its first message: ${error.message}`);
      }
    },
    /** Waits until the bot works on nothing. */
    idle: (botId) => t.until(async () => (await t.state(botId))?.status === "idle", "the bot to be idle"),
    /** The bot as the host's event stream last sent it. */
    async state(botId) {
      const controller = new AbortController();
      const response = await request("/events?since=0", { signal: controller.signal });
      let text = "";
      const reader = response.body.getReader();
      // sleep-ok: the event stream has no end marker once caught up: it is read for a moment, then cut.
      const end = setTimeout(() => controller.abort(), 1500);
      try {
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          text += Buffer.from(value).toString();
        }
      } catch {
        // The stream stays open: aborted once it had time to catch up.
      }
      clearTimeout(end);
      let bot = null;
      for (const line of text.split("\n").filter((l) => l.startsWith("data:"))) {
        const event = JSON.parse(line.slice(5));
        if (event.type === "bot" && (event.bot?.id ?? event.id) === botId) bot = event.bot ?? event;
      }
      return bot;
    },
    /** Answers each permission card of `botId` with its option of `kind` (allow_once, reject_once), as a user would, or
     * only the cards whose tool (the card's `tool`: server, name) `which` picks; `done` says how many it answered. */
    answerCards(botId, kind, which = () => true) {
      let running = true;
      const answered = new Set();
      const done = (async () => {
        while (running) {
          const entries = await t.history(botId).catch(() => []);
          for (const card of entries.filter((e) => e.kind === "permission" && e.data.status === "pending" && !answered.has(e.id) && which(e.data.tool))) {
            const option = card.data.options.find((o) => o.kind === kind);
            if (!option) throw new Error(`the permission card has no ${kind} option: ${JSON.stringify(card.data.options)}`);
            await api("respondPermission", { entryId: card.id, optionId: option.optionId });
            answered.add(card.id);
          }
          await sleep(300); // sleep-ok: the poll interval for new permission cards.
        }
        return answered.size;
      })();
      // Awaited only once the turn is over: a failed answer until then fails the turn, not the whole check.
      done.catch(() => {});
      return { stop: () => (running = false), done };
    },
    /** Stops the turn `sent` and says how long it took to end; throws unless it ended cancelled within the limit. */
    async stopTurn(botId, sent) {
      const at = Date.now();
      await api("stop", { botId });
      const answer = await Promise.race([sent.done, sleep(30_000).then(() => null) /* sleep-ok: the deadline of the race, not a wait */]);
      if (!answer) throw new Error("the stopped turn didn't end within 30 s");
      const seconds = (answer.endedAt - at) / 1000;
      if (seconds < 0) throw new Error(`the turn ended ${answer.status} (${answer.stopReason}) before the Stop: ${answer.reply ?? ""}`);
      if (answer.stopReason !== "cancelled") throw new Error(`the stopped turn ended ${answer.status} (${answer.stopReason}), not cancelled: ${answer.reply ?? ""}`);
      if (seconds > STOP_LIMIT_SECONDS) throw new Error(`the stopped turn took ${seconds.toFixed(1)} s to end (the host's kill, not the agent)`);
      await t.idle(botId);
      return `stopped in ${seconds.toFixed(1)} s`;
    },
    /** The bot's chat as if its user had left it `minutes` ago, which *Compact while idle* goes by: moved back in the
     * record the running host keeps in its store. */
    leftAlone(botId, minutes) {
      const store = new DatabaseSync(path.join(data, "codync.db"), { timeout: 10_000 });
      try {
        const { changes } = store
          .prepare("UPDATE kv SET v = json_set(v, '$.lastTurn', CAST(? AS INTEGER)) WHERE k LIKE ?")
          .run(Date.now() - minutes * 60_000, `compaction.${botId}.%`);
        if (!changes) throw new Error("the host keeps no record of the chat's conversation");
      } finally {
        store.close();
      }
    },
    /** The next turn after a stop gets its answer. */
    async nextTurn(botId) {
      const answer = await t.send(botId, "CODYNC-NEXT: are you there?").done;
      completed(answer);
      if (answer.reply?.trim() !== "next-ok") throw new Error(`the turn after the stop answered ${JSON.stringify(answer.reply)}`);
      return "the next turn answered";
    },
  };
  return t;
}
