package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.longOrNull

/** A login of the chain: an agent on one of its login profiles, or (with none) on the login the computer already has. */
data class Login(val backend: String, val loginProfile: String? = null)

/** One step of a bot's fallback chain: an agent (the bot's own too, on another [loginProfile]), and the model to use on it. */
@Serializable
data class Fallback(val backend: String = "", val command: String? = null, val model: String? = null, val modelOptions: Map<String, String> = emptyMap(),
    val loginProfile: String? = null) {
    val login: Login get() = Login(backend, loginProfile)
}

/**
 * The fallback a bot runs on right now (`agentStep`): its step, agent, login and model with its settings, since when, and why
 * it left the one before. [headBack]: the bot's own login rests no more, so its next message goes back to it.
 */
@Serializable
data class AgentStep(val step: Int = 0, val agent: String = "", val model: String? = null, val since: Long = 0, val reason: String? = null,
    val loginProfile: String? = null, val modelOptions: Map<String, String> = emptyMap(), val headBack: Boolean = false) {
    val login: Login get() = Login(agent, loginProfile)
}

/** The login the bot is set to run on. */
val Bot.login: Login get() = Login(backend, loginProfile)

/** What a bot's chat runs on now, as its message box shows it: the fallback it is on, else its own agent, login and model. */
val Bot.chatPick: ThreadPick get() = agentStep?.let { ThreadPick(it.login, ThreadSetup.Model.of(it.model, it.modelOptions)) }
    ?: ThreadPick(login, ThreadSetup.Model.of(model, modelOptions))

/** [login]'s rest, unless it's over: the whole login's, not one of its models'. */
fun Bot.restOf(login: Login, now: Long = System.currentTimeMillis()): Resting? = resting.firstOrNull { it.login == login && it.model == null && it.until > now }

/** What a login row of a model menu says of [login]'s rest ([Resting.seatLine]): the whole login's, else one of its models'. */
fun Bot.seatRest(login: Login, now: Long = System.currentTimeMillis()): Resting? =
    restOf(login, now) ?: resting.firstOrNull { it.login == login && it.model != null && it.until > now }

/** The login a fallback fell back from, and how it rests: until when and why (`usageLimit`, `signedOut`…). */
data class HeadRest(val until: Long, val reason: String)

/**
 * The first line of a model menu on a fallback, as a phrase and its names: [to] runs now because [own] can't, and resets
 * at [rest]'s time on a usage limit (another rest names its reason); once [back], the next message goes to [own] again.
 */
fun fallbackStatusPhrase(to: String, own: String, rest: HeadRest?, back: Boolean, clock: (Long) -> String): FallbackPhrase = when {
    back -> FallbackPhrase("{own} has recovered; your next message goes back to it", mapOf("own" to own))
    rest == null -> FallbackPhrase("Using {to} while {own} can't answer", mapOf("to" to to, "own" to own))
    rest.reason == "usageLimit" ->
        FallbackPhrase("Using {to}: {own} reached its usage limit, resets {time}", mapOf("to" to to, "own" to own, "time" to clock(rest.until)))
    else -> FallbackPhrase("Using {to} while {own} ${Resting(reason = rest.reason).phrase}", mapOf("to" to to, "own" to own))
}

/** A model family as a sentence names it: "fable" → "Fable". */
fun modelFamilyName(family: String): String = family.replaceFirstChar { it.uppercase() }

/**
 * A sentence before it's translated: the phrase, and the names to put in once it's read in the app's language.
 */
data class FallbackPhrase(val key: String, val values: Map<String, String>)

/**
 * The Agent card's first line while the bot runs on a fallback, as a phrase and its names; null on its own agent. [name]
 * says what to call a login ("Claude Code (Work)" on a login profile), the computer's own by its name too when asked,
 * which tells two logins of one agent apart; [clock] writes a time. Translating the phrase before the names go in keeps
 * a name that holds " while " from being read as the sentence's own word.
 */
fun Bot.stepBannerPhrase(name: (Login, own: Boolean) -> String, clock: (Long) -> String, now: Long = System.currentTimeMillis()): FallbackPhrase? {
    val step = agentStep?.login ?: return null
    val same = step.backend == backend
    val (to, own) = name(step, same) to name(login, same)
    val rest = restOf(login, now)
    if (rest == null) return FallbackPhrase("Using {to} while {own} can't answer", mapOf("to" to to, "own" to own))
    // A reset time is real only for a usage limit; another rest names what it is (signed out, rate limited…).
    return if (rest.reason == "usageLimit") FallbackPhrase("Using {to} until {own} resets at {time}", mapOf("to" to to, "own" to own, "time" to clock(rest.until)))
    else FallbackPhrase("Using {to} while {own} ${rest.phrase}", mapOf("to" to to, "own" to own))
}

/** The login the draft is set to run on. */
val BotDraft.login: Login get() = Login(backend, loginProfile)

/** The logins of this agent a new step can still take: the computer's own (first, as null) and its signed-in login profiles, without the ones in [taken]. */
fun AgentBackend.freeLogins(taken: List<Login>): List<String?> =
    (listOf<String?>(null) + loginProfiles.orEmpty().filter { it.signedIn }.map { it.id }).filter { Login(id, it) !in taken }

/** The logins of the bot's own agent ([own]'s) a new step is best on, as the fallback editor suggests them: its other
 *  signed-in ones the chain ([taken]) doesn't have, which pick up the same session, so nothing of the conversation is lost. */
fun AgentBackend.suggestedLogins(own: Login, taken: List<Login>): List<Login> =
    if (id != own.backend) emptyList() else freeLogins(taken).filter { it != null || signedIn != false }.map { Login(id, it) }

/** The logins a chat's box can switch to (the desktop's `readySeats`): a default login still waiting on a sign-in is left
 *  out, unless it's the one in use ([on]). Null: the usual ones. */
fun AgentBackend.readyLogins(on: Login): List<String?>? =
    if (signedIn != false || on == Login(id)) null else loginProfileChoices(on.loginProfile.takeIf { on.backend == id }).map { it.id }

/** The logins [step] can pick on this agent: the free ones, and its own, even one that has signed out since. */
fun AgentBackend.stepLogins(step: Login, taken: List<Login>): List<String?> =
    freeLogins(taken).let { if (step.loginProfile in it) it else it + step.loginProfile }

/** A step on this agent: [own] (the step before it changed agent) when it's on this agent and its login isn't elsewhere in
 *  the chain ([taken]), else its first free login with its default model. */
fun AgentBackend.stepOn(taken: List<Login>, own: Fallback? = null): Fallback =
    if (own != null && own.backend == id && own.login !in taken) own else Fallback(id, loginProfile = freeLogins(taken).firstOrNull())

/** One row of an agent picker: an agent on one of its logins, named "Claude Code · Work". */
data class LoginSeat(val login: Login, val name: String)

/**
 * Every login of these agents as picker rows: each agent's default login, then its login profiles. [logins]: the ones of an
 * agent that can be picked (null its default login), when not all can; by default the default login and the signed-in
 * profiles, with [on]'s. The default login is named only on an agent that has login profiles ([default] until the user
 * names it); [unnamed] is a profile without a name.
 */
fun List<AgentBackend>.loginSeats(on: Login, default: String, unnamed: String, logins: ((AgentBackend) -> List<String?>?)? = null): List<LoginSeat> =
    flatMap { backend ->
        val ids = logins?.invoke(backend) ?: (listOf<String?>(null) + backend.loginProfileChoices(on.loginProfile.takeIf { on.backend == backend.id }).map { it.id })
        ids.map { id ->
            val login = if (id != null) backend.loginProfiles?.firstOrNull { it.id == id }?.name ?: unnamed
                else if (backend.loginProfiles != null) backend.defaultLoginProfile?.name ?: default else null
            LoginSeat(Login(backend.id, id), if (login != null) "${backend.name} · $login" else backend.name)
        }
    }

/** The agents a step can use: each with a login the rest of the chain ([taken]) doesn't have, and the ones [keep] is on
 *  while no other step has that login (a step keeps its own login, even one that has signed out since). */
fun List<AgentBackend>.usable(taken: List<Login>, keep: List<Login> = emptyList()): List<AgentBackend> =
    filter { backend -> keep.any { it.backend == backend.id && it !in taken } || backend.freeLogins(taken).isNotEmpty() }

/** The agent the bot runs on right now: its fallback's while it's on one. */
val Bot.runningAgent: String get() = agentStep?.agent ?: backend

/** The bots run more than one agent, so the roster marks each with its agent's logo. */
fun List<Bot>.mixesAgents(): Boolean = filter { it.kind != "group" }.mapTo(HashSet()) { it.runningAgent }.size > 1

/**
 * A login of a bot's chain that rests until `until` (ms): `usageLimit`, `rateLimited`, `signedOut`… With [model] (a model
 * family: "fable", "opus"), only that model of the login rests, on its own limit; the login runs its next model meanwhile.
 */
@Serializable
data class Resting(val agent: String = "", val until: Long = 0, val reason: String = "", val loginProfile: String? = null,
    val model: String? = null) {
    val login: Login get() = Login(agent, loginProfile)

    /** Its line under the agent, with `until` as [time]: "Usage resets 3:00 PM", "Resting until 3:00 PM". */
    fun line(time: String): String = if (reason == "usageLimit") "Usage resets $time" else "Resting until $time"

    /** Its note on a login row of a model menu, as a phrase to translate before [time] goes in: "Resets 3:00 PM" (for one
     *  model of it, the row puts that model's name first: "Fable · Resets 3:00 PM"). */
    fun seatLine(time: String): FallbackPhrase = FallbackPhrase("Resets {time}", mapOf("time" to time))

    /** Why it rests, in the banner's words: "is signed out", "is rate limited"… A usage limit says when it resets instead, and a missing model or mode never rests an agent (`rest::record`). */
    val phrase: String get() = when (reason) {
        "outOfCredits" -> "is out of credits"
        "rateLimited" -> "is rate limited"
        "overloaded" -> "is overloaded"
        "signedOut" -> "is signed out"
        "notStarting" -> "couldn't start"
        else -> "can't answer"
    }
}

/** Most fallbacks a bot has (the host refuses more). */
const val MAX_FALLBACKS = 3

/** The list with the fallback at [index] moved one place up ([by] -1) or down (+1); unchanged at either end. */
fun List<Fallback>.moved(index: Int, by: Int): List<Fallback> {
    val to = index + by
    if (index !in indices || to !in indices) return this
    return toMutableList().apply { add(to, removeAt(index)) }
}

/** How a turn waiting for a usage limit to reset stands ([ResendNotice]). */
enum class ResendState { Pending, Sent, Cancelled }

/** A turn every agent of the chain rested for, as its notice says (`resend`): its messages go out again at [at] (ms). */
data class ResendNotice(val at: Long, val state: ResendState)

/** This notice's waiting turn; null for none, or one this app can't read. */
val Entry.resend: ResendNotice? get() {
    val fields = data["resend"] as? JsonObject ?: return null
    val at = (fields["at"] as? JsonPrimitive)?.longOrNull ?: return null
    val state = when ((fields["state"] as? JsonPrimitive)?.takeIf { it.isString }?.content) {
        "pending" -> ResendState.Pending
        "sent" -> ResendState.Sent
        "cancelled" -> ResendState.Cancelled
        else -> return null
    }
    return ResendNotice(at, state)
}

/** One model of a login reached its own limit, and the next one of its agent carries on (`modelFallback`): "Fable", "Opus". */
data class ModelFallbackNotice(val agent: String, val from: String, val to: String, val resetsAt: Long?) {
    /** Its line, as a phrase and its names: "Fable reached its weekly limit; Opus carries on". */
    val phrase: FallbackPhrase get() = FallbackPhrase("{from} reached its weekly limit; {to} carries on", mapOf("from" to from, "to" to to))
}

/** This notice's model fallback; null for none, or one this app can't read. */
val Entry.modelFallback: ModelFallbackNotice? get() {
    val fields = data["modelFallback"] as? JsonObject ?: return null
    fun text(key: String) = (fields[key] as? JsonPrimitive)?.takeIf { it.isString }?.content?.takeIf { it.isNotEmpty() }
    return ModelFallbackNotice(text("agent").orEmpty(), text("from") ?: return null, text("to") ?: return null,
        (fields["resetsAt"] as? JsonPrimitive)?.longOrNull)
}
