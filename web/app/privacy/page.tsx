import type { Metadata } from "next";
import Link from "next/link";
import { EMAIL, GITHUB } from "../links";
import { canonical } from "../site";

export const metadata: Metadata = { title: "Privacy Policy", description: "What Codync stores and where: bots and chats stay on your computer, the relay forwards only end-to-end encrypted data, and agents run with your own logins.", ...canonical("/privacy") };

export default function Privacy() {
  return (
    <main className="flex-1 flex flex-col items-center px-6 py-16">
      <article className="max-w-2xl w-full space-y-6">
        <h1 className="text-3xl font-bold text-white">Privacy Policy</h1>
        <p className="text-neutral-400 text-sm">Last updated: December 26, 2026</p>

        <Section title="Overview">
          Codync is an independent open-source project by leepokai (&quot;we&quot;, &quot;us&quot;). It lets you message the AI agents that run on your own computer. It is built so that your files, conversations and credentials stay on your devices.
        </Section>

        <Section title="What stays on your devices">
          <ul className="list-disc pl-5 space-y-2">
            <li><strong>Bots and conversations</strong> are stored by the Codync host on your computer (in <code>~/.codync</code>). Your phone keeps a cache so the app opens instantly.</li>
            <li><strong>Your phone talks to your computer</strong> directly over your local network or Tailscale, or, away from home, through our relay, which only forwards end-to-end encrypted data it can&apos;t read. A message you send while your computer is offline waits in the relay, still encrypted for your computer, for up to 24 hours, and is deleted once delivered. If you point a computer at a relay you run yourself, its traffic goes through that relay instead of ours and we receive none of it; its notifications still go through our push relay.</li>
            <li><strong>Agents run with your own logins</strong> (Claude Code, Codex, Cursor and others). Codync never sees or stores their credentials.</li>
            <li><strong>Usage limits</strong> are read on your computer, only for the agents your bots run and the ones you turn on. Your phone gets the limits as percentages, plus any balance or credits an agent reports as text.</li>
          </ul>
        </Section>

        <Section title="Push notifications">
          To notify you when a bot needs you or finishes, your computer sends a short alert (the bot&apos;s name and a one-line preview) through our push relay, a Cloudflare Worker that forwards it to Apple Push Notification service (iPhone) or Firebase Cloud Messaging (Android). The alert is encrypted for your phone, so the relay and those services carry only generic text, and the relay does not store notifications. Your device token is encrypted into a ticket that only the relay can read; your computer never sees the raw token.
        </Section>

        <Section title="Routine webhooks">
          A routine can start when another service sends it a webhook at its public address on our relay. These deliveries are not end-to-end encrypted: the relay receives them over HTTPS, can read their content, and keeps each one until your computer collects it, for up to 72 hours. It also stores the routine&apos;s key to check signatures. With &ldquo;Reach from anywhere&rdquo; off, deliveries no longer reach your computer, but the relay still accepts them at the old public address and keeps them, readable, for up to 72 hours; they run if you turn it back on within that time. To stop them, remove the address from the sender, or delete the routine or replace its key while &ldquo;Reach from anywhere&rdquo; is on.
        </Section>

        <Section title="Cloud assistants">
          If you turn cloud assistants on at a computer and add the Codync connector to ChatGPT, Claude or another assistant, that assistant&apos;s requests to your bots and the bots&apos; replies are not end-to-end encrypted: they pass through our relay over HTTPS, which can read them but doesn&apos;t store them, and the assistant&apos;s provider sees them as part of your conversation there, under its own privacy policy. The same goes for what the assistant reads of your routines (their instructions and recent runs) and the list of your workflows, and, the threads it starts, step by step (its level in MCP access is Auto by default; Read only keeps it from starting any). Letters waiting for an assistant (bots&apos; replies, and what your bots and coding agents write to it) are kept on that computer&apos;s disk, up to 100 per assistant and unread ones for 30 days, until the assistant reads them through the relay. Cloud assistants are off on every computer until you turn them on at that computer, and the relay passes on only requests from your own Codync account.
        </Section>

        <Section title="Codync Cloud (cloud computers)">
          <p className="mb-2">
            Codync Cloud is optional. If you use it, your bots run on a computer in your own account with a cloud provider (Boat, InstaBox, E2B or boxd) instead of your own machine, so your code, agent sign-ins, bots and conversations live on that machine, with the provider.
          </p>
          <ul className="list-disc pl-5 space-y-2">
            <li><strong>Your provider key</strong> is stored by our account service, encrypted, and shown back only by its last four characters. Our service opens it to create your cloud computers, put them to sleep, wake them, back them up and delete them. A Boat key reaches only its <code>codync</code> environment and can&apos;t run commands on a running machine. An InstaBox key reaches every machine in its workspace, an E2B key every sandbox in its project, and a boxd key every machine in its organization; all three can run commands on them, which is how we install Codync there. To add a machine you already have, we run the same setup on it (on Boat, only with a key you gave the <code>exec</code> action).</li>
            <li><strong>Each cloud computer&apos;s vault key</strong>, which unlocks the secrets you save on that computer, is also kept by our service, encrypted. Together with the access above, whoever controls our service could open those secrets.</li>
            <li><strong>The provider runs the hardware</strong> and can in principle read a running machine&apos;s memory and files. Boat documents no encryption at rest for its disks, and its snapshots may be stored outside the EU.</li>
            <li>Your phone and desktop still reach a cloud computer end to end encrypted, through our relay.</li>
          </ul>
        </Section>

        <Section title="Codync account">
          You can sign in to the Codync apps with Apple, Google or GitHub, so your phones can find your computers and reach them through our relay. You can also use them without an account, over Wi-Fi or Tailscale only; a computer in no account then advertises its computer ID and private network addresses on your local network, so your phones can find it there. Your account keeps your email address, an account ID, and the names of the phones and computers you connect with it. You can delete it at any time: see <a href="#delete-account" className="underline">Delete your Codync account</a> below.
        </Section>

        <Section title="Data we collect">
          <p className="mb-2">
            Usage analytics; the registration of each computer that uses our relay (its name, platform, device type, Codync version, public keys and when it was last online), with the public keys of the devices allowed to use it; and the account data described under Codync account. Analytics are on by default (the Windows installer asks first); turn them off on each phone and each computer in Settings (Share usage analytics), and that device stops sending right away.
          </p>
          <ul className="list-disc pl-5 space-y-2">
            <li><strong>What we record:</strong> which features you use, such as opening the app and its screens, setting up and pairing a device (and whether you allow notifications), creating or deleting a bot, sending a message (with the number of attachments, not the files), starting a routine or a voice call, and installing a connector from the catalog. Each event carries the app version, the platform and the agent and model a bot uses.</li>
            <li><strong>On codync.dev:</strong> page views, how long a page stays open and how far it&apos;s scrolled, how fast it loads, and clicks on download and outbound links, counted without cookies; counting them stores nothing on your device.</li>
            <li><strong>Crash and error reports:</strong> when an app crashes or hits an unexpected error, or an agent fails to answer, we record what kind of error it was and where in Codync&apos;s own code it happened (type, function names and line numbers). The error&apos;s message is never sent, and file paths are cut down to Codync&apos;s own files.</li>
            <li><strong>What we never record:</strong> your messages, prompts, code, files, file names or paths, bot names, credentials or anything your agents produce. We don&apos;t store your IP address: it is only used to look up your approximate location (country and city), which is kept with the events.</li>
            <li><strong>Who it&apos;s linked to:</strong> your Codync account when you&apos;re signed in; otherwise a random ID created on that device.</li>
            <li><strong>Codync Cloud computers:</strong> our cloud also records when it wakes one of your Codync Cloud computers, why (a device connected, a message, an access request or a routine) and how long until it was back. This is linked to your account, carries no location, and is sent only while that computer&apos;s own switch is on.</li>
            <li><strong>Why:</strong> to spot bugs sooner and serve you better, by seeing which features work and where people get stuck. It is never sold, never shared for advertising and never used to track you across other apps or websites.</li>
          </ul>
          <p className="mt-2">Codync has no advertising identifiers.</p>
        </Section>

        <Section title="Third-party services">
          <ul className="list-disc pl-5 space-y-2">
            <li><strong>Apple Push Notification service</strong>: delivers notifications and Live Activity updates on iPhone.</li>
            <li><strong>Google Firebase Cloud Messaging</strong>: delivers notifications and live updates on Android.</li>
            <li><strong>Cloudflare Workers</strong>: runs the push relay (nothing stored), the relay between your phone and your computer (computer registrations, messages waiting for an offline computer, webhook deliveries) and the Codync account service, and sends your Codync Cloud computers&apos; wake events (described above) to PostHog; its TURN service forwards a remote screen session&apos;s encrypted video when there&apos;s no direct path.</li>
            <li><strong>Clerk</strong>: runs sign-in for the Codync account, including the sign-in an assistant you connect to Codync uses.</li>
            <li><strong>n0 (iroh public relays)</strong>: only if you connect your computers with codync-network using the default connector. When two of your computers can&apos;t connect directly, their encrypted traffic goes through iroh&apos;s public relays, and they find each other through n0&apos;s address lookup; these see the computers&apos; IP addresses and connection metadata, not what they say. With your own relay or the private connector, none of it reaches n0.</li>
            <li><strong>PostHog (US)</strong>: stores the usage analytics described above, unless you turned them off.</li>
            <li><strong>Vercel</strong>: hosts codync.dev and forwards the site&apos;s analytics to PostHog.</li>
            <li><strong>The AI agents you choose</strong>: they run on your computer under their own terms and privacy policies.</li>
            <li><strong>Boat (EU), InstaBox (US), E2B (US) or boxd (EU)</strong>: only if you start a Codync Cloud computer there. It runs in your own account with that provider, under its terms and privacy policy.</li>
            <li><strong>OpenAI or Google (optional, voice)</strong>: only if you add your own OpenAI or Gemini API key for calls or dictation. In a realtime call, your voice goes from your phone or computer directly to that provider, together with the bot&apos;s name and description and the chat messages it asks for during the call. In a call&apos;s speech mode, and when you dictate a message with the provider, your recording goes to your computer, which sends it to the provider to be transcribed, together with the names of the bots on that computer as spelling hints, and sends the bot&apos;s replies to the provider to be read aloud. All of it is under your account and the provider&apos;s privacy policy. The key is stored encrypted on your computer and sent only to that provider, never to our relay or services; a realtime call gets a short-lived credential made from it. Without a key, voice uses your device&apos;s own speech recognition.</li>
          </ul>
          <p className="mt-2">This policy covers Codync as we publish it. Codync services run by third parties (for example a hosted host or relay) handle your data under their own privacy policies; we don&apos;t operate them and receive none of that data.</p>
        </Section>

        <Section title="Data retention">
          Your bots and conversations live on your devices. Our services keep only these: your account; for each cloud assistant app you connect, its sign-in client, the address and name Codync gives it, its domain and when it last called (until you forget it in Codync or delete your account; the addresses it gave up, renamed or forgotten, stay with your account until you delete it, so they&apos;re never given to another app); each computer&apos;s registration, the devices allowed to use it and its routines&apos; webhook keys, while the computer is registered; a log of account and access changes (30 days); messages waiting for an offline computer (up to 24 hours); and webhook deliveries waiting for it (up to 72 hours). With Codync Cloud, also your provider keys (encrypted) and each cloud computer&apos;s record and vault key (encrypted), until you delete that computer or the key. Delete a bot to remove its conversation; uninstall the host and delete <code>~/.codync</code> to remove all of it. Deleting the phone app removes its cache. Turning analytics off stops new events from being sent.
        </Section>

        <Section id="delete-account" title="Delete your Codync account">
          <p className="mb-2">
            Delete it in the app: on iPhone and Android, tap your picture at the top of the bot list, then <strong>Delete account</strong>; in the desktop app, open the account menu and choose <strong>Delete account</strong>. Without the app, email{" "}
            <a href={`mailto:${EMAIL}?subject=Delete%20my%20Codync%20account`} className="text-white underline">{EMAIL}</a>{" "}
            from the address you sign in with, with the subject &ldquo;Delete my Codync account&rdquo;: we delete it, and the usage analytics linked to it, within 30 days and reply when it&apos;s done. The steps are also on <Link href="/delete-account" className="text-white underline">Delete your account</Link>.
          </p>
          <ul className="list-disc pl-5 space-y-2">
            <li><strong>Deleted:</strong> your sign-in and email address, your account&apos;s list of computers, and every device&apos;s access through the account.</li>
            <li><strong>Kept:</strong> a record that the account was deleted, with the revoked devices&apos; names and keys, so those devices can&apos;t be used with it again; the log of account and access changes (30 days); and, when you delete it in the app, the usage analytics linked to it, until you email us to delete them too. Bots and conversations stay on your computer until you delete them there (see Data retention). Your Codync Cloud computers are put to sleep and we forget your provider keys; the machines stay in your provider account until you delete them there.</li>
          </ul>
        </Section>

        <Section title="Children's privacy">
          Codync is not directed at children under the age of 13.
        </Section>

        <Section title="Changes">
          We may update this policy. Changes will be posted on this page with a new date.
        </Section>

        <Section title="Contact">
          Questions? Email{" "}
          <a href={`mailto:${EMAIL}`} className="text-white underline">{EMAIL}</a> or open an issue at{" "}
          <a href={`${GITHUB}/issues`} className="text-white underline">github.com/leepokai/Codync/issues</a>.
        </Section>

        <div className="pt-4">
          <p className="text-neutral-400">
            <Link href="/terms" className="text-white underline">Terms of Use</Link>
          </p>
        </div>

        <div className="pt-4">
          <Link href="/" className="text-sm text-neutral-500 hover:text-neutral-300 transition-colors">
            &larr; Back to home
          </Link>
        </div>
      </article>
    </main>
  );
}

function Section({ id, title, children }: { id?: string; title: string; children: React.ReactNode }) {
  return (
    <section id={id}>
      <h2 className="text-xl font-semibold text-white mb-2">{title}</h2>
      <div className="text-neutral-400 leading-relaxed">{children}</div>
    </section>
  );
}
