import { ArrowDown } from "@phosphor-icons/react/ssr";
import { CharacterAvatar } from "./live-phone/avatar";

// The manual's pictures of who answers in a group, drawn from a fenced block marked `answers` (mdx-components.tsx), so a
// page stays Markdown and reads the same in llms-full.txt. The first line is the user's message. Each other line is a
// step from top to bottom, `what they do: names`; one in parentheses names those who sit it out.

const faces: Record<string, { shape: string; color: string }> = {
  Alice: { shape: "cloud", color: "green" },
  Bob: { shape: "hex", color: "orange" },
  Carol: { shape: "tablet", color: "violet" },
};

type Step = { does: string; names: string[]; out: boolean };

function step(line: string): Step {
  const out = line.startsWith("(");
  const [does, names] = (out ? line.slice(1, -1) : line).split(": ");
  const bots = names?.split(", ") ?? [];
  if (!bots.length || bots.some((name) => !faces[name])) throw new Error(`An \`answers\` block needs "what they do: names", each with a face here: ${line}`);
  return { does, names: bots, out };
}

export default function WhoAnswers({ text }: { text: string }) {
  const [message, ...lines] = text.trim().split("\n");
  const steps = lines.map(step);
  const last = steps.filter(({ out }) => !out).length - 1;
  return (
    <figure className="mt-5 max-w-[26rem] rounded-3xl border border-neutral-800 p-4">
      <p className="ml-auto w-fit max-w-[88%] rounded-2xl bg-neutral-800 px-3.5 py-2 text-sm leading-relaxed text-neutral-100">
        <span className="sr-only">You: </span>
        {message.replace(/^You: /, "")}
      </p>
      <ol>
        {steps.map(({ does, names, out }, i) => (
          <li key={does} className={out ? "mt-4 opacity-60" : "mt-2"}>
            {out ? null : <ArrowDown size={16} className="mb-2 ml-3 text-neutral-500" aria-hidden />}
            <p className="text-xs font-medium text-neutral-300">{does}</p>
            <ul className="mt-1.5 flex flex-wrap gap-2">
              {names.map((name) => (
                // Whoever has the last of several steps brings the answers together: outlined, so the eye finds it.
                <li key={name} className={`flex items-center gap-2 rounded-2xl bg-neutral-900 py-2 pr-4 pl-2.5 text-sm font-medium text-neutral-50 ${i && i === last ? "ring-1 ring-neutral-400" : ""}`}>
                  <CharacterAvatar {...faces[name]} size={24} ink="#fafafa" />
                  {name}
                </li>
              ))}
            </ul>
          </li>
        ))}
      </ol>
    </figure>
  );
}
