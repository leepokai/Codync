package com.codync.android.core

import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.decodeFromJsonElement

/**
 * The computer's networks of the user's computers as phones see them (`networkView`, the `network` event): read-only,
 * since who is in is decided at a computer (CodyncKit `NetworkView`).
 */
@Serializable
data class NetworkView(
    val joined: Boolean = false,
    /** Every network the computer is in, the default first. */
    val networks: List<NetworkInfo> = emptyList(),
    val assistants: Boolean = false,
    /** Cloud assistants can reach this computer at all: it's in a Codync account. */
    val assistantsAvailable: Boolean = false,
    /** This computer's coding agents' sessions with a Network address; hosts before them send none. */
    val sessions: List<NetworkSession> = emptyList(),
    /** The account's cloud assistant apps (ChatGPT, Claude, …), the same on every computer; hosts before them send none. */
    val cloudAssistants: List<CloudAssistant> = emptyList(),
    /** Who may reach this computer, by kind of sender, in the host's order; hosts before the table send none. */
    @Serializable(with = AccessGroupsSerializer::class) val accessRules: List<AccessGroup> = emptyList(),
    /** The computer's limit on a session's wakes by push ([SESSION_WAKES]); null from a host before it. */
    val sessionWakes: Limit? = null,
) {
    /** Something to show: a network, cloud assistants that can reach this computer's bots, coding agents' sessions, the
     * account's cloud assistant apps, or a rule of the user's in the access rules. */
    val shown: Boolean get() = joined || (assistantsAvailable && assistants) || sessions.isNotEmpty() || cloudAssistants.isNotEmpty() ||
        accessRules.hasRules()

    companion object {
        fun decode(value: JsonElement): NetworkView = WireJson.decodeFromJsonElement(value)
    }
}

/** One of the account's cloud assistant apps, with its address on the account (CodyncKit `NetworkView.CloudAssistant`). */
@Serializable
data class CloudAssistant(
    /** Its OAuth client, as the cloud names it. */
    val clientId: String,
    /** Its address name: `chatgpt` is `chatgpt@cloud`. */
    val address: String,
    /** Its name, always shown beside its domain (the label is its own claim, the domain isn't). */
    val label: String,
    val domain: String? = null,
    /** Its last call (Unix ms). */
    val lastSeenAt: Long? = null,
    /** Letters waiting for it on this computer (a count, never their text); hosts before mailboxes send none. */
    val unread: Int = 0,
) {
    /** Under its name: its address and the domain it comes from. */
    val detail: String get() = listOfNotNull("$address@cloud", domain).joinToString(" · ")
}

/**
 * A coding agent's session on the computer (`codync-host mcp network`). [kind], [tier] and [state] stay strings: a
 * newer host may send ones this app doesn't know.
 */
@Serializable
data class NetworkSession(
    /** What bots and other agents message it at. */
    val address: String,
    /** The agent's own title for it; display only. */
    val title: String? = null,
    val kind: String = "other",
    /** The ACP registry id of its logo. */
    val registry: String? = null,
    /** How it gets its mail: `pull` (it checks); later `turn` and `push`. */
    val tier: String = "pull",
    /** Whether its agent runs now (`working`, `idle`, `online`, `offline`); null where nothing can tell. */
    val state: String? = null,
    /** Running now, as far as the computer can tell. */
    val runs: Boolean = false,
    /** Folded under the older ones: neither running nor called in the last day. The host lists running ones first, then the most recent. */
    val older: Boolean = false,
    /** Its last call (Unix ms). */
    val seen: Long? = null,
) {
    /** What its agent does, untranslated, where it says; the dot alone shows online or offline. */
    val stateTitle: String? get() = when (state) { "working" -> "Working"; "idle" -> "Idle"; else -> null }

    /** What the dot says to a screen reader, untranslated, where no word shows (online or offline); with no state, there is no dot. */
    val dotTitle: String? get() = when (state) { "online" -> "Online"; "offline" -> "Offline"; else -> null }

    /** How it gets its mail, untranslated; null for a tier this app doesn't know. */
    val tierTitle: String? get() = when (tier) {
        "pull" -> "Checks its mail"
        "turn" -> "Told of mail at its next step"
        "push" -> "Told of mail as it comes"
        else -> null
    }
}

/** One network the computer is in. */
@Serializable
data class NetworkInfo(
    val id: String,
    /** The network's own id, the same on every computer in it; hosts before 2.29.0 send none. */
    val key: String? = null,
    /** What the user calls it (`home`). */
    val name: String,
    /** This computer's name in it. */
    val computer: String? = null,
    val role: String = "member",
    val computers: List<NetworkComputer> = emptyList(),
    /** Who on its other computers may message this computer's bots, the first match deciding. */
    val rules: List<NetworkRule> = emptyList(),
    /** What a computer no rule matches gets; hosts before 2.49.0 send none and let it in at allow. */
    val defaultAccess: String = "allow",
) {
    /** It as this phone keeps it for while the computer is away: with that computer's own row alone. */
    val kept: NetworkInfo get() = copy(computers = computers.filter { it.me }, rules = emptyList())

    /** The rules' footer, through [tr]: what decides, and what a computer no rule matches gets, unless the default has a
     * row of its own ([listed]), which says it. */
    fun rulesFooter(listed: Boolean, tr: (String) -> String): String = if (listed) {
        tr("The first rule that matches decides. Answers to this computer's own messages always get in.")
    } else if (defaultAccess == "allow") {
        tr("The first rule that matches decides. Without rules, every computer in the network may message every bot here. Answers to this computer's own messages always get in.")
    } else {
        fill(tr("The first rule that matches decides. A computer no rule matches gets {level}. Answers to this computer's own messages always get in."),
            "level" to tr(accessLevelName(defaultAccess)))
    }

    /**
     * How [rule] reads: "Allow: {from} → {to}", with the bots' names where this network knows them. [tr] translates
     * each template before its names go in.
     */
    fun describe(rule: NetworkRule, tr: (String) -> String): String {
        val from = when {
            rule.fromComputer == ANY && rule.fromAgent == ANY -> tr("any bot on any computer")
            // `lead@*` (only from the command line) reads "lead on any computer": never wider than it is.
            rule.fromComputer == ANY -> tr("{bot} on any computer").replace("{bot}", rule.fromAgent)
            rule.fromAgent == ANY -> tr("any bot on {computer}").replace("{computer}", rule.fromComputer)
            else -> fill(tr("{bot} on {computer}"), "bot" to agentName(rule.fromComputer, rule.fromAgent), "computer" to rule.fromComputer)
        }
        val to = if (rule.toAgent == ANY) tr("any bot here") else computers.firstOrNull { it.me }?.let { me ->
            me.agents.firstOrNull { it.id == rule.toAgent }?.name
        } ?: rule.toAgent
        // An access this app doesn't know reads as deny, never wider than it is.
        val access = when (rule.access) {
            "allow" -> "Allow: {from} → {to}"
            "auto" -> "Auto: {from} → {to}"
            "ask" -> "Ask: {from} → {to}"
            else -> "Deny: {from} → {to}"
        }
        return fill(tr(access), "from" to from, "to" to to)
    }

    private fun agentName(computer: String, agent: String): String =
        computers.firstOrNull { it.name.equals(computer, ignoreCase = true) }?.agents?.firstOrNull { it.id == agent }?.name ?: agent

    companion object {
        private const val ANY = "*"
    }
}

@Serializable
data class NetworkComputer(
    val name: String,
    /** `owner`, `admin` or `member`. */
    val role: String = "member",
    /** The computer this phone is paired with. */
    val me: Boolean = false,
    val online: Boolean = false,
    /** One of the user's own, as the computer that says so checks it for a group both take part in; hosts before those send none. */
    val own: Boolean = false,
    /** The bots it offers to the network. */
    val agents: List<NetworkAgent> = emptyList(),
) {
    val roleTitle: String get() = when (role) { "owner" -> "Owner"; "admin" -> "Admin"; else -> "Member" }
    val presence: String get() = when { me -> "This computer"; online -> "Online"; else -> "Away" }
}

@Serializable
data class NetworkAgent(
    val id: String,
    val name: String = id,
    /** `codync` for a bot; hosts before other agents had addresses send none. */
    val kind: String? = null,
    /** Which of the computer's own bots it is, on its own row; hosts before 2.68.0 send none. */
    val bot: String? = null,
)

/** `{fromComputer, fromAgent, toAgent, access}`, `*` meaning any. */
@Serializable
data class NetworkRule(
    val fromComputer: String = "*",
    val fromAgent: String = "*",
    val toAgent: String = "*",
    val access: String = "deny",
    /** The part of it that names nobody now, as the computer finds it (`fromComputer`, `fromAgent`, `toAgent`); null while
     * every part names someone, and from hosts before 2.68.0. */
    val missing: String? = null,
) {
    /** What it says of that part, through [tr]: with its computer or its bot here gone it has no effect; a bot its computer
     * doesn't offer may still write. Null for a part this app doesn't know. */
    fun note(tr: (String) -> String): String? {
        val template = when (missing) {
            "fromComputer" -> "No effect: {computer} isn't in this network."
            "toAgent" -> "No effect: no bot here is called {bot}."
            "fromAgent" -> "{computer} offers no bot called {bot}."
            else -> return null
        }
        return fill(tr(template), "computer" to fromComputer, "bot" to if (missing == "toAgent") toAgent else fromAgent)
    }
}
