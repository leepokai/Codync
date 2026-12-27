package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * What a thread the user starts runs on instead of its bot's setup (`startThread`'s `setup`, iOS and desktop
 * `ThreadSetup`): what it leaves out is the bot's. A thread without a bot names all of it: there is no bot's setup to
 * fall back on.
 */
data class ThreadSetup(
    /** The agent: a thread without a bot names it. */
    val backend: String? = null,
    /** The agent's login profile; "" its default login. */
    val loginProfile: String? = null,
    /** The folder it works in, a full path on the computer. */
    val cwd: String? = null,
    val model: Model? = null,
    val approval: Approval? = null,
    /** A folder on another computer it works in (with a bot only; its thread still runs here, in the bot's folder). */
    val remote: RemoteFolder? = null,
) {
    /**
     * A model with its own settings (effort…): a thread's own, as it starts (`setup.model`) and after ([WorkTask.model],
     * `setThreadModel`). [id] null: the agent's default.
     */
    @Serializable
    data class Model(val id: String? = null, val options: Map<String, String> = emptyMap()) {
        /** As the host takes it: no `id` for the agent's default. */
        fun body(): JsonObject = buildJsonObject {
            id?.let { put("id", it) }
            put("options", buildJsonObject { options.forEach { (key, value) -> put(key, value) } })
        }

        companion object {
            /** [id] with "" read as the agent's default. */
            fun of(id: String?, options: Map<String, String> = emptyMap()) = Model(id?.takeIf { it.isNotEmpty() }, options)

            /** The model [agent] runs on, with its settings. */
            fun of(agent: Fallback) = of(agent.model, agent.modelOptions)

            /** Lenient: a model with no settings, or settings this app can't read, reads as the model alone; anything else that isn't an object is none. */
            fun decode(value: JsonElement?): Model? {
                val fields = value as? JsonObject ?: return null
                val id = (fields["id"] as? JsonPrimitive)?.takeIf { it.isString }?.content
                val options = (fields["options"] as? JsonObject)
                    ?.takeIf { o -> o.values.all { it is JsonPrimitive && it.isString } }
                    ?.mapValues { (_, option) -> (option as JsonPrimitive).content }
                return of(id, options.orEmpty())
            }
        }
    }

    /** The mode it works in ([ModeChoice]); null: the agent's default. */
    data class Approval(val mode: String? = null) {
        companion object {
            /** As the host sends it; null for none. */
            fun decode(value: JsonElement?): Approval? {
                val fields = value as? JsonObject ?: return null
                return Approval(fields.text("mode"))
            }
        }
    }

    /** As `startThread` takes it: what is null is left out. */
    fun body(): JsonObject = buildJsonObject {
        backend?.let { put("backend", it) }
        loginProfile?.let { put("loginProfile", it) }
        cwd?.let { put("cwd", it) }
        model?.let { put("model", it.body()) }
        approval?.let { approval ->
            put("approval", buildJsonObject {
                approval.mode?.let { put("mode", it) }
            })
        }
        remote?.let { put("remote", it.body()) }
    }

    companion object {
        /**
         * A thread without a bot on [login]'s agent, in [home] (null or "": a folder the computer picks), on [model],
         * in [approval]'s mode (the last one's); null: the agent's Auto mode, as a new bot (the desktop's `PLAIN_APPROVAL`).
         */
        fun plain(login: Login, home: String?, model: String?, options: Map<String, String>, approval: Approval? = null) = ThreadSetup(
            backend = login.backend, loginProfile = login.loginProfile.orEmpty(), cwd = home?.takeIf { it.isNotEmpty() },
            model = Model.of(model, options), approval = approval ?: Approval(AgentMode.AUTO),
        )

        /** As the host sends it (`lastPlainThread`'s `setup`; iOS's `Decodable`); null for none. */
        fun decode(value: JsonElement?): ThreadSetup? {
            val fields = value as? JsonObject ?: return null
            return ThreadSetup(fields.text("backend"), fields.text("loginProfile"), fields.text("cwd"),
                Model.decode(fields["model"]), Approval.decode(fields["approval"]))
        }

        /** A thread with a bot, changing from its setup only the folder (here, or [remote] on another computer) and model
         *  picked (null: the bot's); null when it changes nothing. */
        fun withBot(cwd: String?, model: Model?, remote: RemoteFolder? = null): ThreadSetup? =
            if (cwd == null && model == null && remote == null) null else ThreadSetup(cwd = cwd.takeIf { remote == null }, model = model, remote = remote)
    }
}

/** What a thread runs on as its model chip picks it (iOS `ThreadPick`): the agent and login, and the model with its settings. */
data class ThreadPick(val login: Login, val model: ThreadSetup.Model) {
    /** On [login]: another login of the same agent keeps the model, another agent starts on its default one. */
    fun picked(login: Login) = ThreadPick(login, if (login.backend == this.login.backend) model else ThreadSetup.Model())

    companion object {
        /** The last thread without a bot's setup (`lastPlainThread`) as a pick (iOS `ThreadPick(last:)`); null without an agent. */
        fun lastOf(setup: ThreadSetup): ThreadPick? {
            val backend = setup.backend?.takeIf { it.isNotEmpty() } ?: return null
            return ThreadPick(Login(backend, setup.loginProfile?.takeIf { it.isNotEmpty() }), setup.model ?: ThreadSetup.Model())
        }

        /**
         * The pick a thread's model chip sends next (iOS `ThreadModelChip.autosave`), or null: none while the
         * computer is away or the last save is still out ([saving]: saves reach the host in the order picked), nor
         * the one the last save sent ([sent], or the thread's row, [saved]), nor one the host refused ([failed]).
         */
        fun toSend(draft: ThreadPick, saved: ThreadPick, sent: ThreadPick?, failed: ThreadPick?, saving: Boolean, online: Boolean): ThreadPick? =
            draft.takeIf { online && !saving && it != (sent ?: saved) && it != failed }
    }
}

/**
 * What the bot's threads start on, as the host starts them (`fallback::threads`; iOS `Bot.threadsAgent`): with Thread
 * settings on its threads' agent, else its own; with that agent's login and model.
 */
val Bot.threadsAgent: Fallback
    get() = threadAgent ?: Fallback(backend, model = model, modelOptions = modelOptions, loginProfile = loginProfile?.ifEmpty { null })
