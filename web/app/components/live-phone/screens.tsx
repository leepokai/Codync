"use client";

import { useEffect, useRef, useState } from "react";
import { AnimatePresence, motion, useReducedMotion } from "framer-motion";
import {
  ArrowUp,
  CaretDown,
  CaretRight,
  CirclesFour,
  Desktop,
  FunnelSimple,
  ListChecks,
  MagnifyingGlass,
  Microphone,
  PencilSimple,
  Plus,
  Robot,
  Stop,
  User,
  Waveform,
  WifiHigh,
} from "@phosphor-icons/react";
import { AvatarWithStatus, CharacterAvatar, GroupAvatar, type Face, type Mood } from "./avatar";
import { clock, palette, paceDiff, swatch, type Chat, type Entry, type Permission } from "./data";

// The iPhone app's bot list and chat at their real size in points (402 x 874), from CodyncUI's Drawer/, Bots/BotRow.swift,
// Thread/{ChatRows,PermissionCard,Composer}.swift and Chrome.swift.

export const SCREEN = { w: 402, h: 874 };
/** How much of the screen the bot list takes; the chat beside it shows in the rest. */
export const DRAWER = 354;
/** Palette.fieldStrong. */
export const fieldStrong = "rgba(20,20,20,0.12)";
const mono = 'ui-monospace, "SF Mono", SFMono-Regular, Menlo, monospace';
const glass = "bg-white shadow-[0_0_0_0.5px_rgba(0,0,0,0.1),0_6px_18px_rgba(0,0,0,0.07)]";
const focus = "outline-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[#1084FE]";
const press = "transition-transform duration-[50ms] active:scale-[0.98]";
/** Motion.conversation: a critically damped .42 s spring. */
const conversation = { type: "spring", duration: 0.42, bounce: 0 } as const;

export const moodOf = (c: Chat): Mood => (c.activity?.needs ? "needs" : c.activity ? "working" : "idle");
export const faceOf = (c: Chat): Face => ({ shape: c.shape, color: c.color, mood: moodOf(c) });

/** Inline Markdown the demo needs: `code` spans. */
function Inline({ text }: { text: string }) {
  return (
    <>
      {text.split("`").map((part, i) =>
        i % 2 ? (
          <code key={i} style={{ fontFamily: mono, fontSize: "0.94em" }}>
            {part}
          </code>
        ) : (
          part
        ),
      )}
    </>
  );
}

const smooth = (x: number) => {
  const c = Math.max(0, Math.min(1, x));
  return c * c * (3 - 2 * c);
};

/** A 5 × 5 thinking orb's dots (lib/thinking-orb.ts), `fill` setting how full the dot at (u, w) on the unit disc is. */
function halftone(fill: (u: number, w: number) => number) {
  return Array.from({ length: 25 }, (_, i) => {
    const col = i % 5, row = Math.floor(i / 5), u = (col - 2) / 2.5, w = (row - 2) / 2.5;
    const v = Math.max(0, Math.min(1, fill(u, w)));
    return { x: col + 0.5, y: row + 0.5, r: (0.14 + 0.36 * v).toFixed(3), o: (0.5 + 0.5 * v).toFixed(3), on: Math.hypot(u, w) <= 1.0001 };
  }).filter((d) => d.on);
}

/** The app's still poses (ORB_REST): the working ball lit from the upper right, the listening rings. */
const ORB_POSES = {
  working: halftone((u, w) => {
    const a = -0.3 * Math.PI, nz = Math.sqrt(Math.max(0, 1 - u * u - w * w));
    return smooth((0.85 * (u * Math.cos(a) + w * Math.sin(a)) + 0.53 * nz - 0.3) / 0.62);
  }),
  listening: halftone((u, w) =>
    Math.max(
      ...[0, 0.5].map((k) => {
        const phase = (0.55 / 1.9 + k) % 1;
        return Math.exp(-((Math.hypot(u, w) - phase * 1.1) ** 2) / (2 * 0.22 ** 2)) * (1 - phase) ** 0.45;
      }),
    ),
  ),
};

/** Stand-in for ThinkingOrb: its still pose in the given ink (dots never move). */
function Orb({ color, size = 16, state = "working" }: { color: string; size?: number; state?: keyof typeof ORB_POSES }) {
  return (
    <svg width={size} height={size} viewBox="0 0 5 5" aria-hidden className="shrink-0">
      {ORB_POSES[state].map((d, i) => (
        <circle key={i} cx={d.x} cy={d.y} r={d.r} fill={color} fillOpacity={d.o} />
      ))}
    </svg>
  );
}

export function StatusBar() {
  return (
    <div aria-hidden className="absolute inset-x-0 top-0 z-30 flex h-[54px] items-center justify-between pr-[38px] pl-[62px] pt-[10px]">
      <span className="text-[17px] font-semibold tracking-[-0.02em]" style={{ color: palette.text }}>
        9:41
      </span>
      <span className="flex items-center gap-[7px]">
        <svg width="19" height="12" viewBox="0 0 19 12">
          {[0, 1, 2, 3].map((i) => (
            <rect key={i} x={i * 5} y={9 - i * 3} width="3.2" height={3 + i * 3} rx="1" fill={palette.text} />
          ))}
        </svg>
        <WifiHigh size={18} weight="bold" color={palette.text} />
        <svg width="27" height="13" viewBox="0 0 27 13">
          <rect x="0.5" y="0.5" width="23" height="12" rx="3.8" fill="#34C759" />
          <rect x="24.5" y="4" width="1.8" height="5" rx="0.9" fill="#34C759" fillOpacity="0.5" />
          <path d="M13 2.2 8.6 7h3.2l-1 3.8L15.2 6H12z" fill="#fff" />
        </svg>
      </span>
    </div>
  );
}

/** The system draws it at the middle of the screen, whatever the app under it moves. */
export function HomeIndicator() {
  return <div aria-hidden className="pointer-events-none absolute bottom-[8px] left-1/2 z-30 h-[5px] w-[139px] -translate-x-1/2 rounded-full bg-black" />;
}

/* ----------------------------------------------------------------- Roster */

/** What a row says under the name while something goes on. */
function Now({ activity }: { activity: NonNullable<Chat["activity"]> }) {
  return (
    <span className="flex min-w-0 items-center gap-[6px] text-[13px]" style={{ color: activity.needs ? palette.attention : palette.secondary }}>
      {activity.needs ? <Orb state="listening" color={palette.warning} /> : <Orb color={palette.secondary} size={13} />}
      <span className="truncate">{activity.text}</span>
    </span>
  );
}

/** One notification dot, no number: amber while a card waits, else the ink while unread. */
const dotOf = (c: Chat) => {
  if (c.activity?.needs) return { color: palette.warning, label: "Needs you" };
  return c.unread > 0 ? { color: palette.accentFill, label: "Unread" } : null;
};

/** The drawer's list (`DrawerHeader`, `BotRow`). Its rows keep their places while it is open. */
export function Roster({ chats, chosen, open }: { chats: Chat[]; chosen: string; open: (id: string) => void }) {
  const members = (c: Chat) => c.members?.map((id) => faceOf(chats.find((m) => m.id === id)!));
  return (
    <div className="absolute inset-0 bg-white">
      <div aria-hidden className="absolute top-[62px] right-[12px] left-[16px] flex h-[48px] items-center gap-[8px]">
        <div className={`flex h-[44px] w-[70px] items-center justify-center gap-[8px] rounded-full ${glass}`}>
          <span className="flex size-[26px] items-center justify-center rounded-full" style={{ background: palette.surface }}>
            <User size={15} weight="fill" color={palette.secondary} />
          </span>
          <CaretDown size={14} weight="bold" color={palette.text} />
        </div>
        <span className="mr-auto ml-[4px] flex flex-col leading-tight">
          <span className="text-[17px] font-semibold" style={{ color: palette.text }}>Bots</span>
          <span className="text-[12px]" style={{ color: palette.secondary }}>1 connected</span>
        </span>
        <div className={`flex h-[44px] w-[148px] items-center justify-around rounded-full ${glass}`}>
          <FunnelSimple size={20} weight="bold" color={palette.text} />
          <MagnifyingGlass size={20} weight="bold" color={palette.text} />
          <Plus size={20} weight="bold" color={palette.text} />
        </div>
      </div>
      <ul className="absolute inset-x-[8px] top-[118px]">
        {chats.map((c) => {
          const dot = dotOf(c);
          const current = c.id === chosen;
          return (
            <li key={c.id}>
              <button
                type="button"
                onClick={() => open(c.id)}
                aria-current={current ? "page" : undefined}
                className={`flex w-full items-center gap-[12px] rounded-[12px] px-[12px] py-[6px] text-left ${focus} active:bg-black/[0.04]`}
                style={{ background: current ? fieldStrong : undefined }}
              >
                <AvatarWithStatus face={faceOf(c)} members={members(c)} size={34} />
                <span className="flex min-w-0 flex-1 flex-col">
                  <span className={`truncate text-[17px] leading-[22px] ${current || dot ? "font-semibold" : ""}`} style={{ color: palette.text }}>
                    {c.name}
                  </span>
                  {c.activity && <Now activity={c.activity} />}
                </span>
                {dot && <span className="size-[10px] shrink-0 rounded-full" style={{ background: dot.color }} aria-label={dot.label} />}
              </button>
            </li>
          );
        })}
      </ul>
    </div>
  );
}

/** TabRow.swift: the three tabs as icons alone, the one in front on a ground. */
function TabRow() {
  return (
    <div aria-hidden className="absolute bottom-[26px] left-1/2 z-20 flex -translate-x-1/2 gap-[22px]">
      {[
        { I: Robot, size: 26, on: true },
        { I: ListChecks, size: 22, on: false },
        { I: CirclesFour, size: 23, on: false },
      ].map(({ I, size, on }, i) => (
        <span
          key={i}
          className="flex h-[40px] w-[64px] items-center justify-center rounded-full"
          style={{ color: on ? palette.text : palette.secondary, background: on ? fieldStrong : undefined }}
        >
          <I size={size} weight={on ? "fill" : "regular"} />
        </span>
      ))}
    </div>
  );
}

/** DrawerButton: two lines, the lower one shorter, with the highest dot of the bots the page doesn't show. */
function DrawerButton({ dot, open }: { dot: string | null; open: () => void }) {
  return (
    <button type="button" onClick={open} aria-label="Bot list" className={`relative flex size-[44px] items-center justify-center rounded-full ${glass} ${focus} ${press}`}>
      <svg width="22" height="22" viewBox="0 0 22 22" aria-hidden>
        <path d="M2.4 7.5h17.2M2.4 14.5h10.1" stroke={palette.text} strokeWidth="2" strokeLinecap="round" />
      </svg>
      {dot && <span aria-hidden className="absolute top-[11px] right-[9px] size-[9px] rounded-full" style={{ background: dot }} />}
    </button>
  );
}

/* ----------------------------------------------------------------- Thread */

function PermissionCard({ p, respond }: { p: Permission; respond: (outcome: string) => void }) {
  if (p.outcome !== null) return <SettledRequest outcome={p.outcome} />;
  // Each option reads as the agent named it.
  const options = [
    { label: "Yes", strong: true, color: palette.text },
    { label: "Yes, allow all edits during this session", strong: false, color: palette.text },
    { label: "No", strong: false, color: palette.danger },
  ];
  return (
    <div className="mr-[40px] flex flex-col gap-[10px] rounded-[22px] p-[16px]" style={{ background: palette.bubbleAgent }}>
      <div className="flex items-center gap-[8px]">
        <span className="text-[17px] font-semibold" style={{ color: palette.text }}>
          Wants to change files
        </span>
        <span className="size-[7px] rounded-full" style={{ background: palette.warning }} />
      </div>
      <span className="text-[15px]" style={{ fontFamily: mono, color: palette.secondary }}>
        {p.title}
      </span>
      <span className="flex items-center gap-[6px] text-[12px]" style={{ color: palette.tertiary }}>
        <Desktop size={14} weight="fill" /> Runs on MacBook Pro · trailmix
      </span>
      <PaceDiff />
      <div className="mt-[4px] overflow-hidden rounded-[12px]" style={{ background: palette.background }}>
        {options.map((o, i) => (
          <button
            key={o.label}
            type="button"
            disabled={p.answering !== null}
            onClick={() => respond(o.label)}
            className={`flex min-h-[46px] w-full items-center px-[14px] text-left text-[17px] ${focus} -outline-offset-2 active:bg-[#141414]/[0.12]`}
            style={{
              color: o.color,
              fontWeight: o.strong ? 600 : 400,
              borderTop: i ? `0.5px solid ${palette.border}` : undefined,
              opacity: p.answering === null || p.answering === o.label ? 1 : 0.4,
            }}
          >
            <span className="flex-1">{o.label}</span>
            {p.answering === o.label && (
              <Orb color={palette.secondary} size={14} />
            )}
          </button>
        ))}
      </div>
    </div>
  );
}

/** What an answer leaves on its request's line; nothing for the usual one, allowed once. */
const endings: Record<string, string> = { "Yes, allow all edits during this session": "Always allowed", No: "Denied", Cancelled: "Cancelled" };

/** RequestLine.swift's `SettledRequest`: an answered request as one line that opens to its change. */
function SettledRequest({ outcome }: { outcome: string }) {
  const [open, setOpen] = useState(false);
  const ending = endings[outcome];
  return (
    <div className="mr-[40px] flex flex-col">
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className={`flex min-h-[32px] items-center gap-[8px] rounded-[10px] text-left text-[15px] ${focus}`}>
        <PencilSimple size={14} color={palette.secondary} />
        <span style={{ color: palette.secondary }}>Edit pace.js</span>
        <span className="flex gap-[6px] text-[12px]" style={{ fontFamily: mono }}>
          <span style={{ color: palette.added }}>+2</span>
          <span style={{ color: palette.removed }}>−2</span>
        </span>
        {ending && <span className="text-[13px]" style={{ color: outcome === "No" ? palette.text : palette.tertiary }}>{ending}</span>}
        <CaretRight size={10} weight="bold" color={palette.tertiary} style={{ transform: open ? "rotate(90deg)" : undefined }} />
      </button>
      {open && (
        <div className="pb-[6px] pl-[22px]">
          <PaceDiff />
        </div>
      )}
    </div>
  );
}

function PaceDiff() {
  return (
    <div>
      <div className="flex items-center gap-[6px] pb-[4px] text-[12px]" style={{ fontFamily: mono, color: palette.secondary }}>
        <span className="flex-1">pace.js</span>
        <span style={{ color: palette.added }}>+2</span>
        <span style={{ color: palette.removed }}>−2</span>
      </div>
      <pre className="whitespace-pre-wrap rounded-[10px] p-[8px] text-[11px] leading-[1.45] [overflow-wrap:anywhere]" style={{ fontFamily: mono, background: palette.background }}>
        {paceDiff.map((l) => (
          <div key={l} style={{ color: l[0] === "+" ? palette.added : l[0] === "-" ? palette.removed : palette.secondary }}>
            {l}
          </div>
        ))}
      </pre>
    </div>
  );
}

/** WorkingIndicator: the live activity line with its timer. */
function Working({ activity, since }: { activity: NonNullable<Chat["activity"]>; since: number }) {
  const [s, setS] = useState(since);
  useEffect(() => {
    const id = setInterval(() => setS((v) => v + 1), 1000);
    return () => clearInterval(id);
  }, []);
  const ink = activity.needs ? palette.warning : palette.secondary;
  return (
    <div className="mr-[40px] flex w-fit items-center gap-[8px] rounded-[18px] px-[16px] py-[12px]" style={{ background: palette.bubbleAgent }} role="status">
      <Orb state={activity.needs ? "listening" : "working"} color={ink} />
      <span className="truncate text-[15px]" style={{ color: ink }}>
        {activity.text}
      </span>
      <span className="text-[13px] tabular-nums" style={{ color: palette.tertiary }}>
        {Math.floor(s / 60)}:{String(s % 60).padStart(2, "0")}
      </span>
    </div>
  );
}

function Row({ entry, prev, chats, respond }: { entry: Entry; prev?: Entry; chats: Chat[]; respond: (id: string, outcome: string) => void }) {
  const start = !prev || prev.kind !== entry.kind || (prev.kind === "agent" && entry.kind === "agent" && prev.author !== entry.author);
  switch (entry.kind) {
    case "separator":
      return (
        <p className="pt-[10px] text-center text-[13px]" style={{ color: palette.tertiary }}>
          {entry.text}
        </p>
      );
    case "user":
      return (
        <div className={`flex flex-col items-end gap-[4px] pl-[40px] ${start ? "pt-[12px]" : "pt-[4px]"}`}>
          <p className="rounded-[18px] px-[16px] py-[10px] text-[17px] leading-[22px] whitespace-pre-wrap" style={{ background: palette.bubbleUser, color: palette.text }}>
            {entry.text}
          </p>
        </div>
      );
    case "agent": {
      const author = entry.author ? chats.find((c) => c.id === entry.author) : undefined;
      return (
        <div className={`flex flex-col items-start gap-[4px] pr-[40px] ${start ? "pt-[12px]" : "pt-[4px]"}`}>
          {author && start && (
            <span className="flex items-center gap-[8px] text-[15px] font-medium" style={{ color: swatch(author.color) }}>
              <CharacterAvatar shape={author.shape} color={author.color} size={26} />
              {author.name}
              {entry.at !== undefined && <span className="text-[13px] font-normal" style={{ color: palette.tertiary }}>{clock(entry.at)}</span>}
            </span>
          )}
          <p className="rounded-[18px] px-[16px] py-[10px] text-[17px] leading-[22px]" style={{ background: palette.bubbleAgent, color: palette.text }}>
            <Inline text={entry.text} />
          </p>
        </div>
      );
    }
    case "permission":
      return (
        <div className={entry.permission.outcome === null ? "pt-[12px]" : "pt-[4px]"}>
          <PermissionCard p={entry.permission} respond={(o) => respond(entry.id, o)} />
        </div>
      );
  }
}

/** The message box (ComposerRows.swift): one row at rest, two while it is written in, the words over the buttons. */
const BOX = { row: 48, rows: 86, button: 34 };

function Composer({ chat, send, stop, written }: { chat: Chat; send: (text: string) => void; stop: () => void; written: (over: boolean) => void }) {
  const [draft, setDraft] = useState("");
  const [over, setOver] = useState(false);
  useEffect(() => written(over), [over, written]);
  const busy = chat.activity !== null;
  const group = !!chat.members;
  const placeholder = group ? "Message · @ to pick" : busy ? `Queue a message for ${chat.name}` : `Ask ${chat.name}`;
  const state = draft.trim() ? "send" : busy && !group ? "stop" : group ? "send" : "call";
  const enabled = state !== "send" || !!draft.trim();
  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    if (state === "stop") return stop();
    if (!draft.trim()) return;
    send(draft.trim());
    setDraft("");
  };
  const inputRef = useRef<HTMLInputElement>(null);
  return (
    <form onSubmit={submit} className="absolute inset-x-[16px] bottom-[80px] z-20">
      <div
        // A press beside the words writes too, without taking the focus from them first.
        onMouseDown={(e) => {
          if (e.target instanceof Element && e.target.closest("button, input")) return;
          e.preventDefault();
          inputRef.current?.focus();
        }}
        className={`relative p-[7px] transition-[border-radius] duration-200 motion-reduce:transition-none ${glass} focus-within:shadow-[0_0_0_1px_rgba(0,0,0,0.25),0_6px_18px_rgba(0,0,0,0.07)]`}
        style={{ borderRadius: over ? 22 : BOX.row / 2 }}
      >
        <div
          className="transition-[padding] duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none"
          // At rest the words stand between the + and the buttons at the end; a group has only Send here.
          style={over ? { padding: `2px 0 ${BOX.button + 2}px` } : { padding: group ? `0 ${BOX.button}px 0 0` : `0 ${BOX.button * 2 + 20}px 0 ${BOX.button}px` }}
        >
          <input
            ref={inputRef}
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
            onFocus={() => setOver(true)}
            onBlur={() => setOver(false)}
            placeholder={placeholder}
            aria-label={placeholder}
            className={`h-[34px] w-full min-w-0 bg-transparent px-[10px] text-[17px] text-ellipsis outline-none placeholder:text-[#B4B4B4] ${over ? "" : "placeholder:text-center"}`}
            style={{ color: palette.text }}
          />
        </div>
        <div className="pointer-events-none absolute inset-x-[7px] bottom-[7px] flex items-center gap-[8px] [&>button]:pointer-events-auto">
          {!group && (
            <button
              type="button"
              aria-label="Add files"
              onClick={() => inputRef.current?.focus()}
              className={`flex size-[34px] shrink-0 items-center justify-center rounded-full ${focus} ${press}`}
              style={{ background: palette.bubbleAgent }}
            >
              <Plus size={16} color={palette.text} />
            </button>
          )}
          <span className="flex-1" />
          {!group && (
            <span
              aria-hidden={!over}
              className={`flex items-center gap-[4px] px-[8px] text-[15px] transition-opacity duration-200 motion-reduce:transition-none ${over ? "" : "opacity-0"}`}
              style={{ color: palette.secondary }}
            >
              Default
              <CaretDown size={10} weight="bold" color={palette.tertiary} />
            </span>
          )}
          {!group && (
            <button
              type="button"
              aria-label="Dictate"
              title="Dictation is in the app"
              onClick={() => inputRef.current?.focus()}
              className={`flex size-[34px] shrink-0 items-center justify-center rounded-full ${focus} ${press}`}
              style={{ background: palette.bubbleAgent }}
            >
              <Microphone size={16} color={palette.text} />
            </button>
          )}
          <motion.button
            type="submit"
            layout
            transition={{ duration: 0.2, ease: [0.22, 1, 0.36, 1] }}
            disabled={!enabled}
            aria-label={state === "stop" ? "Stop" : state === "call" ? "Call" : "Send"}
            title={state === "call" ? "Voice call is in the app" : undefined}
            onClick={state === "call" ? (e) => { e.preventDefault(); inputRef.current?.focus(); } : undefined}
            className={`flex h-[34px] shrink-0 items-center justify-center rounded-full ${focus} ${press}`}
            style={{
              width: state === "call" ? 46 : 34,
              // The call button's room is kept whichever button shows, so what is beside it stays. A group has none here.
              marginLeft: group || state === "call" ? 0 : 46 - 34,
              background: state === "send" && !enabled ? palette.accentDim : palette.accentFill,
              color: state === "send" && !enabled ? palette.tertiary : "#fff",
            }}
          >
            {state === "stop" ? <Stop size={14} weight="fill" /> : state === "call" ? <Waveform size={17} weight="bold" /> : <ArrowUp size={16} weight="bold" />}
          </motion.button>
        </div>
      </div>
    </form>
  );
}

export function Thread({
  chat,
  chats,
  openList,
  send,
  respond,
  stop,
}: {
  chat: Chat;
  chats: Chat[];
  openList: () => void;
  send: (text: string) => void;
  respond: (entryId: string, outcome: string) => void;
  stop: () => void;
}) {
  const reduce = useReducedMotion();
  const scroller = useRef<HTMLDivElement>(null);
  const [writing, setWriting] = useState(false);
  const members = chat.members?.map((id) => faceOf(chats.find((m) => m.id === id)!));
  const count = chat.entries.length;
  useEffect(() => {
    const el = scroller.current;
    el?.scrollTo({ top: el.scrollHeight, behavior: reduce ? "auto" : "smooth" });
  }, [count, chat.activity, reduce, writing]);
  // The approval was waiting 1:36 when the demo opens, like the screenshot.
  const since = chat.activity?.needs ? 96 : 0;
  const dots = chats.filter((c) => c.id !== chat.id).map((c) => dotOf(c)?.color);
  return (
    <div className="absolute inset-0 bg-white">
      <div className="absolute inset-x-[16px] top-[62px] z-20 flex items-center justify-between">
        <DrawerButton dot={dots.find((d) => d === palette.warning) ?? dots.find(Boolean) ?? null} open={openList} />
        <div className="flex flex-col items-center">
          <span className="flex items-center gap-[6px]">
            {members ? <GroupAvatar members={members} size={22} /> : <CharacterAvatar {...faceOf(chat)} size={22} />}
            <span className="text-[16px] font-semibold" style={{ color: palette.text }}>
              {chat.name}
            </span>
          </span>
          <span className="flex items-center gap-[4px] text-[12px] font-medium" style={{ color: palette.secondary }}>
            <WifiHigh size={12} weight="bold" /> Connected
          </span>
        </div>
        <div aria-hidden className={`flex h-[44px] items-center gap-3 rounded-full px-3 ${glass}`}>
          <MagnifyingGlass size={20} color={palette.text} />
          <Desktop size={24} weight="fill" color={palette.text} />
        </div>
      </div>
      <div aria-hidden className="pointer-events-none absolute inset-x-0 top-0 z-10 h-[132px] bg-[linear-gradient(#fff_78%,rgba(255,255,255,0))]" />
      <div
        ref={scroller}
        className="absolute inset-0 overflow-y-auto px-[16px] pt-[132px] [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
        // It ends 7 over the box, which stands 80 from the bottom.
        style={{ paddingBottom: 87 + (writing ? BOX.rows : BOX.row) }}
        aria-label={`Conversation with ${chat.name}`}
        role="log"
      >
        <div className="flex min-h-full flex-col justify-end">
          <AnimatePresence initial={false}>
            {chat.entries.map((e, i) => (
              <motion.div key={e.id} layout="position" initial={{ opacity: 0, y: 12 }} animate={{ opacity: 1, y: 0 }} transition={conversation}>
                <Row entry={e} prev={chat.entries[i - 1]} chats={chats} respond={respond} />
              </motion.div>
            ))}
            {chat.activity && (
              <motion.div
                key={`activity-${chat.activity.text}`}
                layout="position"
                initial={{ opacity: 0, y: 12 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0 }}
                transition={conversation}
                className="pt-[12px]"
              >
                <Working activity={chat.activity} since={since} />
              </motion.div>
            )}
          </AnimatePresence>
        </div>
      </div>
      <div aria-hidden className="pointer-events-none absolute inset-x-0 bottom-0 z-10 h-[104px] bg-[linear-gradient(rgba(255,255,255,0),#fff_32px)]" />
      <Composer key={chat.id} chat={chat} send={send} stop={stop} written={setWriting} />
      <TabRow />
    </div>
  );
}
