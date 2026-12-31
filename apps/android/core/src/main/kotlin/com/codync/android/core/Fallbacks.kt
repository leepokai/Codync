package com.codync.android.core

import kotlinx.serialization.Serializable

/** A login of the chain: an agent on one of its login profiles, or (with none) on the login the computer already has. */
@Serializable
data class Login(val backend: String, val loginProfile: String? = null)

/** One step of a bot's fallback chain: an agent (the bot's own too, on another [loginProfile]), and the model to use on it. */
@Serializable
data class Fallback(val backend: String = "", val command: String? = null, val model: String? = null, val modelOptions: Map<String, String> = emptyMap(),
    val loginProfile: String? = null) {
    val login: Login get() = Login(backend, loginProfile)

    /** Whether [other] is the same step: the same login on the same model. One login comes again on another model. */
    fun sameStep(other: Fallback): Boolean = login == other.login && chainModel(model) == chainModel(other.model)
}

/** A model as the chain compares it: null, empty and `default` are all the agent's default (the host's `step_key`). */
fun chainModel(model: String?): String? = model?.takeIf { it.isNotEmpty() && it != "default" }

/** The chain behind a head now on [head], as the host's `chain::behind` keeps it: its steps on the head's login go, but a
 *  login it has more than once (the user's steps from one model to another) keeps its steps on other models. */
fun List<Fallback>.behind(head: Fallback): List<Fallback> {
    val onLogin = count { it.login == head.login }
    return filter { it.login != head.login || (onLogin > 1 && !it.sameStep(head)) }
}

/**
 * What a fallback's lines call the step ([on], running [onModel]) and the head: their logins ([name]; `own` names the
 * computer's own login too when both are one agent's), and two models of one login by their models ("Claude Code · opus",
 * [default] for the agent's default).
 */
fun fallbackNames(on: Login, onModel: String?, head: Login, headModel: String?, default: String, name: (Login, own: Boolean) -> String): Pair<String, String> {
    if (on != head) return (on.backend == head.backend).let { same -> name(on, same) to name(head, same) }
    val login = name(on, false)
    return "$login · ${chainModel(onModel) ?: default}" to "$login · ${chainModel(headModel) ?: default}"
}

/**
 * The fallback a bot runs on right now (`agentStep`): its step, agent, login and model with its settings, since when, and why
 * it left the one before. [headBack]: the bot's own login rests no more, so its next message goes back to it; [headRest]: how
 * it rests (its login, or its own model on it; null once it doesn't, and from an older host).
 */
@Serializable
data class AgentStep(val step: Int = 0, val agent: String = "", val model: String? = null, val since: Long = 0, val reason: String? = null,
    val loginProfile: String? = null, val modelOptions: Map<String, String> = emptyMap(), val headBack: Boolean = false,
    val headRest: ThreadFallback.Rest? = null) {
    val login: Login get() = Login(agent, loginProfile)

    /** The step as the chain lists it, to tell which of its rows is in use. */
    val fallback: Fallback get() = Fallback(agent, model = model, modelOptions = modelOptions, loginProfile = loginProfile)
}

/** The login the bot is set to run on. */
val Bot.login: Login get() = Login(backend, loginProfile)

/** What a bot's chat runs on now, as its message box shows it: the fallback it is on, else its own agent, login and model. */
val Bot.chatPick: ThreadPick get() = agentStep?.let { ThreadPick(it.login, ThreadSetup.Model.of(it.model, it.modelOptions)) }
    ?: ThreadPick(login, ThreadSetup.Model.of(model, modelOptions))

/** [login]'s rest, unless it's over: the whole login's, not one of its models'. */
fun Bot.restOf(login: Login, now: Long = System.currentTimeMillis()): Resting? = resting.firstOrNull { it.login == login && it.model == null && it.until > now }

/** The rest of [model] on [login], unless it's over; null when that model runs. */
fun Bot.restOf(login: Login, model: String?, now: Long = System.currentTimeMillis()): Resting? =
    resting.firstOrNull { it.login == login && it.rests(model) && it.until > now }

/** Whether it's the rest of model [runs] alone, as the host names it (`rest::model_key`): Claude Code's by family ("opus"
 *  for `claude-opus-4-5`, and for its default), any other agent's by its id, `default` without one. */
private fun Resting.rests(runs: String?): Boolean = when {
    model.isNullOrEmpty() -> false
    agent == "claude" -> (chainModel(runs) ?: "opus").contains(model, ignoreCase = true)
    else -> model == (chainModel(runs) ?: "default")
}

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

/**
 * The model menu's one-line status on a fallback (the whole sentence is [fallbackStatusPhrase]): [model] the head's where the
 * step runs on the head's own login, [reason] why it can't answer as a key ("Usage limit", "Signed out"), and [detail] when it
 * resets (a usage limit) or that it is back. The login it stands in for shows as its icon, not its name.
 */
data class FallbackShort(val model: String?, val reason: String, val detail: FallbackPhrase?)

/** [fallbackShort]'s fields for a step on [on] standing in for [head] (on [headModel]; [default]: the agent's default). */
fun fallbackShort(on: Login, head: Login, headModel: String?, rest: HeadRest?, back: Boolean, default: String, clock: (Long) -> String): FallbackShort {
    val model = if (on == head) chainModel(headModel) ?: default else null
    return when {
        back -> FallbackShort(model, "Recovered", FallbackPhrase("Your next message goes back to it", emptyMap()))
        rest == null -> FallbackShort(model, "Can't answer", null)
        else -> FallbackShort(model, Resting(reason = rest.reason).reasonName,
            FallbackPhrase("Resets {time}", mapOf("time" to clock(rest.until))).takeIf { rest.reason == "usageLimit" })
    }
}

/** The model resting alone, as a sentence names it: Claude Code's by its family ("fable" → "Fable"), any other agent's by
 *  its id, as its provider writes it, and the agent's own as [default]; null when the whole login rests. */
fun Resting.modelName(default: String): String? = when {
    model == "default" -> default
    agent == "claude" -> model?.replaceFirstChar { it.uppercase() }
    else -> model
}

/**
 * A sentence before it's translated: the phrase, and the names to put in once it's read in the app's language.
 */
data class FallbackPhrase(val key: String, val values: Map<String, String>)

/**
 * The Agent card's first line while the bot runs on a fallback, as a phrase and its names; null on its own agent: the
 * same words as the model menu's status row ([fallbackStatusPhrase]), so every client says one thing. [name] says what
 * to call a login ("Claude Code (Work)" on a login profile), the computer's own by its name too when asked, which tells
 * two logins of one agent apart; [clock] writes a time.
 */
fun Bot.stepBannerPhrase(name: (Login, own: Boolean) -> String, clock: (Long) -> String, now: Long = System.currentTimeMillis(),
    default: String = "Default"): FallbackPhrase? {
    val step = agentStep ?: return null
    val (to, own) = fallbackNames(step.login, step.model, login, model, default, name)
    return fallbackStatusPhrase(to, own, headRest(now), step.headBack, clock)
}

/** How the bot's own agent rests while it runs on a fallback: as the host says (its own model's rest included), else (an
 *  older host) its login's. */
fun Bot.headRest(now: Long = System.currentTimeMillis()): HeadRest? =
    agentStep?.headRest?.let { HeadRest(it.until, it.reason) } ?: restOf(login, now)?.let { HeadRest(it.until, it.reason) }

/** The login the draft is set to run on. */
val BotDraft.login: Login get() = Login(backend, loginProfile)

/** The default login as a list of one (null), or none while it isn't there to run on. */
private val AgentBackend.ownLogin: List<String?> get() = if (hasDefaultLogin) listOf(null) else emptyList()

/** The logins of this agent a step can run on: the computer's own while it's there (first, as null) and its signed-in
 *  login profiles. Empty: nothing to run the agent on, so no picker lists it. */
val AgentBackend.stepLoginIds: List<String?> get() = ownLogin + loginProfiles.orEmpty().filter { it.signedIn }.map { it.id }

/** The logins the chain ([taken]) doesn't have yet. A login it has comes again only on another model. */
fun AgentBackend.freeLogins(taken: List<Login>): List<String?> = stepLoginIds.filter { Login(id, it) !in taken }

/** The logins of the bot's own agent ([own]'s) a new step is best on, as the fallback editor suggests them: its other
 *  signed-in ones the chain ([taken]) doesn't have, which pick up the same session, so nothing of the conversation is lost. */
fun AgentBackend.suggestedLogins(own: Login, taken: List<Login>): List<Login> =
    if (id != own.backend) emptyList() else freeLogins(taken).map { Login(id, it) }

/** The logins [step] can pick on this agent: every signed-in one (one the chain has, on another model), and its own, even
 *  one that has signed out since. */
fun AgentBackend.stepLogins(step: Login): List<String?> = stepLoginIds.let { if (step.loginProfile in it) it else it + step.loginProfile }

/** A step on this agent: [own] (the step before it changed agent) when it's on this agent, else its first login the chain
 *  ([taken]) doesn't have (else its first: the user picks another model there) with its default model. */
fun AgentBackend.stepOn(taken: List<Login>, own: Fallback? = null): Fallback =
    if (own != null && own.backend == id) own else Fallback(id, loginProfile = freeLogins(taken).firstOrNull())

/** One row of an agent picker: an [agent] on one of its logins, whose name ([account]) shows on an agent that has several. */
data class LoginSeat(val login: Login, val agent: String, val account: String? = null) {
    /** "Claude Code · Work". */
    val name: String get() = if (account != null) "$agent · $account" else agent
}

/**
 * Every login of these agents as picker rows: each agent's default login, then its login profiles. [logins]: the ones of an
 * agent that can be picked (null its default login), when not all can; by default the default login while it's there
 * ([AgentBackend.hasDefaultLogin]) and the signed-in profiles, with [on]'s. An agent without a login has no row:
 * Marketplace lists it, to sign in to. The default login is named only on an agent that has login profiles ([default]
 * until the user names it); [unnamed] is a profile without a name.
 */
fun List<AgentBackend>.loginSeats(on: Login, default: String, unnamed: String, logins: ((AgentBackend) -> List<String?>?)? = null): List<LoginSeat> =
    flatMap { backend ->
        val own = if (on == Login(backend.id)) listOf(null) else backend.ownLogin
        val ids = logins?.invoke(backend) ?: (own + backend.loginProfileChoices(on.loginProfile.takeIf { on.backend == backend.id }).map { it.id })
        ids.map { id ->
            val login = if (id != null) backend.loginProfiles?.firstOrNull { it.id == id }?.name ?: unnamed
                else if (backend.loginProfiles != null) backend.defaultLoginProfile?.name ?: default else null
            LoginSeat(Login(backend.id, id), backend.name, login)
        }
    }

/** The agent the bot runs on right now: its fallback's while it's on one. */
val Bot.runningAgent: String get() = agentStep?.agent ?: backend

/** The bots run more than one agent, so the roster marks each with its agent's logo. */
fun List<Bot>.mixesAgents(): Boolean = filter { it.kind != "group" }.mapTo(HashSet()) { it.runningAgent }.size > 1

/**
 * A login of a bot's chain that rests until `until` (ms): `usageLimit`, `rateLimited`, `signedOut`… With [model]
 * (Claude Code's family, "opus", else the model's id), only that model of the login rests; the login's others go on.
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

    /** Beside an agent's name, as a phrase to translate before [time] goes in: "Resets 3:00 PM", or why it rests where no
     *  time says it better ("Signed out"). */
    fun shortLine(time: String): FallbackPhrase = if (reason == "usageLimit") seatLine(time) else FallbackPhrase(reasonName, emptyMap())

    /** Why it rests, in the banner's words: "is signed out", "is rate limited"… A usage limit says when it resets instead, and a missing model or mode never rests an agent (`rest::record`). */
    val phrase: String get() = when (reason) {
        "outOfCredits" -> "is out of credits"
        "rateLimited" -> "is rate limited"
        "overloaded" -> "is overloaded"
        "signedOut" -> "is signed out"
        "notStarting" -> "couldn't start"
        else -> "can't answer"
    }

    /** Why it rests, in a word or two: "Usage limit", "Signed out"… */
    val reasonName: String get() = when (reason) {
        "usageLimit" -> "Usage limit"
        "outOfCredits" -> "Out of credits"
        "rateLimited" -> "Rate limited"
        "overloaded" -> "Overloaded"
        "signedOut" -> "Signed out"
        "notStarting" -> "Couldn't start"
        else -> "Can't answer"
    }
}

/** What a login makes of a fallback step (the desktop's `freeStep`): a step on it ([Step]), or none because the chain runs
 *  every model it lists ([Used]), or none yet because its list hasn't come or is empty ([Unknown]). */
sealed interface Landing {
    data class Step(val step: Fallback) : Landing
    data object Used : Landing
    data object Unknown : Landing
}

/** The step [login] can take in a chain that has [taken]: [keep] there (its model and settings) where no step has that
 *  model, else the agent's default on a login the chain doesn't have, else the first listed model it doesn't run yet (the
 *  default last). */
fun landing(login: Login, taken: List<Fallback>, models: AgentModels?, keep: Fallback? = null): Landing {
    val on = (keep ?: Fallback(login.backend)).copy(backend = login.backend, loginProfile = login.loginProfile)
    fun free(model: String?) = taken.none { it.sameStep(on.copy(model = model)) }
    if (keep != null && free(on.model)) return Landing.Step(on)
    val listed = models?.models.orEmpty().map { it.id }.filter { it != models?.agentDefault?.id }
    val candidates = if (taken.any { it.login == login }) listed + listOf<String?>(null) else listOf<String?>(null)
    val index = candidates.indexOfFirst(::free)
    if (index >= 0) return Landing.Step(Fallback(login.backend, command = on.command, model = candidates[index], loginProfile = login.loginProfile))
    return if (listed.isEmpty()) Landing.Unknown else Landing.Used
}

/** One choice of the fallback editor's + (the desktop's `AddChoice`): the step it adds, whether it's suggested (another
 *  login of the head's agent: the same session carries on), and [unknown] while its login's list hasn't come. */
data class FallbackChoice(val step: Fallback, val suggested: Boolean, val unknown: Boolean = false)

/** What the fallback editor's + offers (the desktop's `addChoices`): the head's agent on its other signed-in logins the
 *  chain doesn't have, on the head's model; then that agent's logins the chain has, each on a model it doesn't run yet;
 *  then every other installed agent's, the logins the chain doesn't have first. A login that runs all its models already
 *  isn't offered; one whose list hasn't come comes last. [taken] starts with [head]. */
fun addChoices(backends: List<AgentBackend>, head: Fallback, taken: List<Fallback>, models: (Login) -> AgentModels?): List<FallbackChoice> {
    val logins = taken.map { it.login }
    val own = backends.firstOrNull { it.id == head.backend && it.id != "custom" }
    val suggested = own?.suggestedLogins(head.login, logins).orEmpty()
        .map { FallbackChoice(head.copy(loginProfile = it.loginProfile, command = null), suggested = true) }
    fun on(backend: String, profile: String?): List<FallbackChoice> {
        val login = Login(backend, profile)
        return when (val landed = landing(login, taken, models(login))) {
            Landing.Used -> emptyList()
            Landing.Unknown -> listOf(FallbackChoice(Fallback(backend, loginProfile = profile), suggested = false, unknown = true))
            is Landing.Step -> listOf(FallbackChoice(landed.step, suggested = false))
        }
    }
    fun AgentBackend.again(all: List<String?>) = all.filter { it !in freeLogins(logins) }
    val ownAgain = own?.let { b -> b.again(b.stepLogins(head.login)).flatMap { on(b.id, it) } }.orEmpty()
    val others = backends.filter { it.id != head.backend && it.available }.flatMap { b -> (b.freeLogins(logins) + b.again(b.stepLoginIds)).flatMap { on(b.id, it) } }
    // The ones that can't be added yet go last.
    val rest = ownAgain + others
    return suggested + rest.filterNot { it.unknown } + rest.filter { it.unknown }
}
