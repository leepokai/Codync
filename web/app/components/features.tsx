import Phone from "./phone";
import SectionHeader from "./section-header";
import StepScroller from "./step-scroller";

const steps = [
  {
    title: "Message anyone",
    body: "Each bot is a contact with a name, a face, an agent and a folder. You get its answer for every turn, without the tool calls and thoughts in between.",
    visual: <Phone src="/screens/answer.webp" alt="Scout's reply: it added weeklyTotals to src/pace.js with a test, and all tests pass" />,
  },
  {
    title: "Put a few in a room",
    body: "In a group chat, name the bots you want with @. They answer at the same time, each from its own view, and the last one you name reads the others and sums up. They can even run on different computers of yours.",
    visual: <Phone src="/screens/group.webp" alt="Ship room group chat: Reviewer sums up the other answers and asks Scout for a date check" />,
  },
  {
    title: "Approve from your phone",
    body: "Edits and commands arrive as cards: allow once, always allow or deny. A notification comes only when a bot needs you or finishes.",
    visual: <Phone src="/screens/approval.webp" alt="An approval card on the iPhone: a bot asks to edit src/pace.js, with choices to allow once, allow during this session or deny" />,
  },
  {
    title: "Glance without opening the app",
    body: "Widgets, Live Activities and the Dynamic Island show what your bots are doing on iPhone.",
    visual: <Phone src="/screens/activity.webp" alt="A Live Activity: Reviewer is running the test suite, with a thinking orb" />,
  },
];

// How working with the bots goes, step by step.
export default function Features() {
  return (
    <section className="px-4 pt-24 sm:px-6 md:pt-32">
      <div className="mx-auto max-w-6xl">
        <SectionHeader label="How it works" title="Message your bots like a team.">
          Talk to one bot, or put a few in a room. You stay in charge of what they do.
        </SectionHeader>
        <div className="mt-16 md:mt-0">
          <StepScroller steps={steps} />
        </div>
      </div>
    </section>
  );
}
