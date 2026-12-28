import type { Metadata } from "next";
import AgentLanding from "../components/agent-landing";
import { agentPages } from "../agents/agents";
import { canonical } from "../site";

const page = agentPages[1];

export const metadata: Metadata = { title: page.title, description: page.description, ...canonical("/codex-iphone") };

export default function Page() {
  return <AgentLanding page={page} />;
}
