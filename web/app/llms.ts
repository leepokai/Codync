// llms.txt (llmstxt.org) and llms-full.txt for AI answer engines. The facts are hand-written in llms-intro.md;
// the page lists come from the same data as the sitemap, so a new doc, agent page or comparison shows up by itself.
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { agentPages } from "./agents/agents";
import { rivals } from "./compare/rivals";
import { docPages, docSections } from "./docs/pages";
import { SITE } from "./site";

const intro = () => readFile(join(process.cwd(), "app/llms-intro.md"), "utf8");

const link = (title: string, path: string, note?: string) => `- [${title}](${SITE}${path})${note ? `: ${note}` : ""}`;

function pages(): string {
  return [
    "## Pages",
    "",
    link("Website", "", "overview, pricing and FAQ"),
    link("Free AI agent app", "/free-ai-agent-app", "what free means and what the bots do"),
    ...agentPages.map((a) => link(a.title, `/${a.slug}`, a.description)),
    link("Comparisons", "/compare", "Codync side by side with similar apps"),
    ...rivals.map((r) => link(`Codync vs ${r.name}`, `/compare/${r.slug}`, r.summary)),
    link("codync-mem", "/codync-mem", "the open-source Rust crate behind the bots' memory"),
    link("Full user manual in one file", "/llms-full.txt"),
  ].join("\n");
}

function manual(): string {
  return [
    "## User manual",
    ...docSections.flatMap((s) => ["", `### ${s.title}`, "", ...s.pages.map((p) => link(p.title, `/docs/${p.slug}`, p.description))]),
  ].join("\n");
}

const OPTIONAL = `## Optional

- [Launch film (YouTube)](https://youtu.be/QAhyZWpV70U)
- [Product Hunt](https://www.producthunt.com/products/codync?launch=codync-2)
- [Privacy policy](${SITE}/privacy) · [Terms](${SITE}/terms)`;

export async function llmsTxt(): Promise<string> {
  return [await intro(), pages(), manual(), OPTIONAL].join("\n\n") + "\n";
}

/** Every docs page in sidebar order, with site-relative links made absolute so each one stands alone. */
export async function llmsFullTxt(): Promise<string> {
  const docs = await Promise.all(
    docPages.map(async (p) => {
      const body = await readFile(join(process.cwd(), `content/docs/${p.slug}.mdx`), "utf8");
      return `# ${p.title}\n\nURL: ${SITE}/docs/${p.slug}\n\n${body.replace(/\]\(\//g, `](${SITE}/`).trim()}`;
    }),
  );
  return [await intro(), ...docs].join("\n\n---\n\n") + "\n";
}

export const textResponse = (body: string) => new Response(body, { headers: { "Content-Type": "text/plain; charset=utf-8" } });
