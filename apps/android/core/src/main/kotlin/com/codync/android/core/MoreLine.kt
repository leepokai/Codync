package com.codync.android.core

/**
 * The line under a card's name on the More tab: what would make somebody open it (CodyncKit `MoreLine`), in the
 * app's language ([tr] in each of the four). With [needsYou], something behind the card waits for the user.
 */
data class MoreLine(val text: String, val needsYou: Boolean = false) {
    companion object {
        /** A run that waits for an approval comes before how many workflows there are. */
        fun workflows(workflows: List<WorkflowSummary>, tr: (String) -> String): MoreLine =
            waiting(workflows.count { it.needsYou }, tr)
                ?: MoreLine(if (workflows.isEmpty()) tr("No workflows yet") else "${workflows.size}")

        /** Every computer's open browsers. */
        fun browsers(open: List<BrowserState.Open>, tr: (String) -> String): MoreLine =
            waiting(open.count { it.needsYou }, tr)
                ?: if (open.isEmpty()) MoreLine(tr("No open browsers")) else counting(tr("{count} open"), open.size)

        /** A computer in two of the networks counts once. */
        fun network(view: NetworkView?, tr: (String) -> String): MoreLine {
            val computers = view?.networks.orEmpty().flatMap { it.computers }.groupBy { it.name }.values
            if (computers.isEmpty()) return MoreLine(tr("No network yet"))
            val online = computers.count { same -> same.any { it.me || it.online } }
            return MoreLine(fill(tr("{online} of {count} online"), "online" to "$online", "count" to "${computers.size}"))
        }

        /** The connectors and skills added to the computer. */
        fun marketplace(installed: Int, tr: (String) -> String): MoreLine =
            if (installed == 0) MoreLine(tr("Nothing installed")) else counting(tr("{count} installed"), installed)

        private fun waiting(count: Int, tr: (String) -> String): MoreLine? =
            if (count == 0) null else counting(tr(if (count == 1) "{count} needs you" else "{count} need you"), count).copy(needsYou = true)

        private fun counting(phrase: String, count: Int) = MoreLine(fill(phrase, "count" to "$count"))
    }
}
