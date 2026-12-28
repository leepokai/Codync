import { OpenAiLogo } from "@phosphor-icons/react/ssr";
import { preload } from "react-dom";

// Agent brand marks: Simple Icons slugs, and OpenAI's mark from Phosphor for Codex.
const simpleIcons = {
  claude: "claude",
  gemini: "googlegemini",
  cursor: "cursor",
  copilot: "githubcopilot",
  opencode: "opencode",
} as const;

export type Agent = keyof typeof simpleIcons | "codex";

export const agentName: Record<Agent, string> = {
  claude: "Claude Code",
  codex: "Codex",
  gemini: "Gemini CLI",
  cursor: "Cursor",
  copilot: "Copilot",
  opencode: "OpenCode",
};

/** The agents the site names, in order. */
export const agents: Agent[] = ["claude", "codex", "gemini", "cursor", "copilot", "opencode"];

// Marks drawn in their brand's color on any surface, like the apps' agent logos (docs/design/visual-language.md#agent-logos);
// the others are black marks, drawn in ink.
const brand: Partial<Record<Agent, string>> = { claude: "D97757", gemini: "9178C7" };

type Ink = "light" | "dark";

const src = (agent: keyof typeof simpleIcons, ink: Ink = "light") =>
  `https://cdn.simpleicons.org/${simpleIcons[agent]}/${brand[agent] ?? (ink === "light" ? "ffffff" : "0a0a0a")}`;

/** Fetches the marks up front, for marks that only mount later (the hero's rotating agent). */
export function preloadAgentMarks(agents: Agent[]) {
  for (const agent of agents) if (agent !== "codex") preload(src(agent), { as: "image" });
}

/** `ink`, for the black marks: light for dark surfaces (the default), dark for light surfaces. */
export default function AgentMark({ agent, className, ink = "light" }: { agent: Agent; className: string; ink?: Ink }) {
  if (agent === "codex") {
    return <OpenAiLogo weight="fill" className={`${ink === "light" ? "text-neutral-50" : "text-neutral-950"} ${className}`} />;
  }
  return (
    // eslint-disable-next-line @next/next/no-img-element -- brand marks from Simple Icons
    <img src={src(agent, ink)} alt="" width={18} height={18} className={className} />
  );
}
