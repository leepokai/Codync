package com.codync.android.core

/**
 * The line under a card's name on the Extensions page: what would make somebody open it (CodyncKit `ExtensionLine`), in the
 * app's language ([tr] in each of the four). With [needsYou], something behind the card waits for the user.
 */
data class ExtensionLine(val text: String, val needsYou: Boolean = false) {
    companion object {
        /** A run that waits for an approval comes before how many workflows there are. */
        fun workflows(workflows: List<WorkflowSummary>, tr: (String) -> String): ExtensionLine =
            waiting(workflows.count { it.needsYou }, tr)
                ?: ExtensionLine(if (workflows.isEmpty()) tr("No workflows yet") else "${workflows.size}")

        /** Every computer's open browsers. */
        fun browsers(open: List<BrowserState.Open>, tr: (String) -> String): ExtensionLine =
            waiting(open.count { it.needsYou }, tr)
                ?: if (open.isEmpty()) ExtensionLine(tr("No open browsers")) else counting(tr("{count} open"), open.size)

        /** A computer in two of the networks counts once. */
        fun network(view: NetworkView?, tr: (String) -> String): ExtensionLine {
            val computers = view?.networks.orEmpty().flatMap { it.computers }.groupBy { it.name }.values
            if (computers.isEmpty()) return ExtensionLine(tr("No network yet"))
            val online = computers.count { same -> same.any { it.me || it.online } }
            return ExtensionLine(fill(tr("{online} of {count} online"), "online" to "$online", "count" to "${computers.size}"))
        }

        /** The connectors and skills added to the computer. */
        fun marketplace(installed: Int, tr: (String) -> String): ExtensionLine =
            if (installed == 0) ExtensionLine(tr("Nothing installed")) else counting(tr("{count} installed"), installed)

        private fun waiting(count: Int, tr: (String) -> String): ExtensionLine? =
            if (count == 0) null else counting(tr(if (count == 1) "{count} needs you" else "{count} need you"), count).copy(needsYou = true)

        private fun counting(phrase: String, count: Int) = ExtensionLine(fill(phrase, "count" to "$count"))
    }
}
