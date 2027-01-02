package com.codync.android.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

/** Where in a git project a thread works: in the project itself, or in a worktree of its own (iOS `ThreadPlace`). */
@Serializable
enum class ThreadPlace {
    @SerialName("here") Here,
    @SerialName("worktree") Worktree;

    /** As `startThread` takes it. */
    val wire: String get() = serializer().descriptor.getElementName(ordinal)
}

/** A bot by its computer and its id there. */
data class BotOn(val computerId: String, val botId: String)

/**
 * Who a new thread is with, where it works and what it runs on, as its page has them (iOS `NewThreadChoice`). The next one starts
 * from what this one had, kept on this device for each account. What is null is the bot's to say: its default folder, its worktree
 * mode, its threads' model.
 */
@Serializable
data class NewThreadChoice(
    val computerId: String,
    /** Null: no bot. */
    val botId: String? = null,
    /** The folder, a full path; null for the default (the bot's first project, or a folder of its own). */
    val cwd: String? = null,
    /** With a bot, a folder on another computer in place of one here. */
    val remote: RemoteFolder? = null,
    val place: ThreadPlace? = null,
    /** The model picked: with a bot, on the agent and login its threads started on then; without one, with its agent and login. */
    val model: ThreadPick? = null,
    /** Without a bot, the mode it works in once a [model] was picked; null: the agent's Auto mode. */
    val approval: ThreadSetup.Approval? = null,
) {
    /** The bot it is with; null for none. */
    val bot: BotOn? get() = botId?.let { BotOn(computerId, it) }

    /** What the next one starts from: without a bot the computer keeps what it ran on (`lastPlainThread`). */
    val forNext: NewThreadChoice get() = if (botId == null) copy(model = null, approval = null) else this

    /** Without a bot, what it runs on: what was picked, else what the [last] one on that computer did (`lastPlainThread`), else [first]. */
    fun plainPick(last: ThreadSetup?, first: ThreadPick): ThreadPick = model ?: last?.let(ThreadPick::lastOf) ?: first

    /** Its mode, which goes with the agent; null: that one's Auto mode. */
    fun plainApproval(last: ThreadSetup?): ThreadSetup.Approval? =
        if (model == null) last?.takeIf { ThreadPick.lastOf(it) != null }?.approval else approval

    companion object {
        /**
         * What the page opens with: [last]'s while its bot, or without one its computer, is among those that can start a thread;
         * else no bot on the first computer that can, else the [lead] bot, else the first.
         */
        fun first(last: NewThreadChoice?, bots: List<BotOn>, lead: BotOn?, plains: List<String>): NewThreadChoice? = when {
            last != null && (last.bot?.let { it in bots } ?: (last.computerId in plains)) -> last
            plains.isNotEmpty() -> NewThreadChoice(plains.first())
            else -> (lead ?: bots.firstOrNull())?.let { NewThreadChoice(it.computerId, it.botId) }
        }
    }
}

// A new thread with this bot, as its page has it.

/** The folder it works in when none is picked: the bot's default project, else its own. */
val Bot.threadFolder: String get() = projects.firstOrNull() ?: cwd

/** Whether it may name its place: in a git project of the bot, or in a folder on another computer, which makes the worktree there. */
fun Bot.offersPlace(choice: NewThreadChoice): Boolean = choice.remote != null || isGitProject(choice.cwd ?: threadFolder)

/** The place [choice] stands for: the one picked, else the bot's worktree mode's; null for side by side, where it is a worktree
 *  only once another thread works there. */
fun Bot.place(choice: NewThreadChoice): ThreadPlace? = choice.place ?: if (choice.remote != null) ThreadPlace.Here else when (WorktreeMode.of(worktreeMode)) {
    WorktreeMode.Always -> ThreadPlace.Worktree
    WorktreeMode.Off -> ThreadPlace.Here
    WorktreeMode.SideBySide, null -> null
}

/** What it runs on: the model picked, while the bot's threads start on the agent and login it was picked on, else theirs. */
fun Bot.pick(choice: NewThreadChoice): ThreadPick {
    val own = ThreadPick(threadsAgent.login, ThreadSetup.Model.of(threadsAgent))
    return choice.model?.takeIf { it.login == own.login } ?: own
}

/** [choice] with [model] picked; the one the bot's threads start on is none, and stays the bot's to say. */
fun Bot.choosing(model: ThreadSetup.Model, choice: NewThreadChoice): NewThreadChoice =
    choice.copy(model = null).let { own -> if (pick(own).model == model) own else own.copy(model = ThreadPick(threadsAgent.login, model)) }

/** What it sends in place of the bot's setup; its place only to a computer that [takesPlace], where one is offered. */
fun Bot.setup(choice: NewThreadChoice, takesPlace: Boolean): ThreadSetup? = ThreadSetup.withBot(
    cwd = choice.cwd, model = pick(choice).model.takeUnless { it == ThreadSetup.Model.of(threadsAgent) }, remote = choice.remote,
    place = choice.place.takeIf { takesPlace && offersPlace(choice) },
)
