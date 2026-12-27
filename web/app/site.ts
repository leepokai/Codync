import type { Metadata } from "next";

// Canonical site URL and the descriptions shared by metadata, JSON-LD, robots and the sitemap.
export const SITE = "https://www.codync.dev";

/** The search snippet: kept under 160 characters so it isn't cut off. */
export const DESCRIPTION =
  "Bring Claude Code, Codex or any of 40+ AI agents and your own subscription, then message them as bots from iPhone, Mac, Windows or Linux. Free and open source.";

/** The long form, for structured data and AI answer engines. */
export const ABOUT =
  "Codync is the open-source Grok Bot alternative, and a Muse and Dots alternative too. 100% free. It is agent-agnostic: bring Claude Code, Codex, Gemini CLI, Cursor, Copilot, OpenCode or any of 40+ AI agents, with the subscription you already pay for, and message them as persistent bots for code and everyday life from your iPhone, Android phone, Mac, Windows PC or Linux desktop. Group chats, quote replies, approvals, memory, remote screen and voice, on your own computer or on a free Codync Cloud computer on your own Boat, InstaBox, E2B or boxd account, and bots on your other computers reach each other over a private peer-to-peer network. Native on iPhone and Android, a desktop app for Mac, Windows and Linux, and a terminal UI over SSH. No subscription to Codync, no hidden fees.";

/** Open Graph fields every page shares; a page that sets its own `openGraph` replaces the layout's, so it spreads these. */
export const OPEN_GRAPH: NonNullable<Metadata["openGraph"]> = {
  type: "website",
  siteName: "Codync",
  locale: "en_US",
  // A page's own openGraph drops the root opengraph-image.png, so the image is named here too.
  images: [{ url: "/opengraph-image.png", width: 1200, height: 630, type: "image/png" }],
};

/** A page's canonical URL, also given as its `og:url`. */
export function canonical(path: string) {
  return { alternates: { canonical: path }, openGraph: { ...OPEN_GRAPH, url: path } };
}
