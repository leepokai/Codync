package com.codync.android.core

import kotlinx.serialization.KSerializer
import kotlinx.serialization.Serializable
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/**
 * A workflow on the connected computer. Field names match the host JSON.
 * An unrecognized step kind decodes as [NodeKind.Unknown] so one detail can stay read-only
 * without failing the rest of the sync.
 */
@Serializable
enum class NodeKind {
    Trigger, Prompt, Agent, Condition, Approval, Output, Text, Note, Shape, Unknown;

    val wire: String
        get() = when (this) {
            Trigger -> "trigger"
            Prompt -> "prompt"
            Agent -> "agent"
            Condition -> "condition"
            Approval -> "approval"
            Output -> "output"
            Text -> "text"
            Note -> "note"
            Shape -> "shape"
            Unknown -> "unknown"
        }

    val isAnnotation: Boolean get() = this == Text || this == Note || this == Shape
    val isStep: Boolean get() = !isAnnotation && this != Unknown

    companion object {
        fun fromWire(raw: String): NodeKind = entries.firstOrNull { it.wire == raw } ?: Unknown
    }
}

object NodeKindSerializer : KSerializer<NodeKind> {
    override val descriptor = PrimitiveSerialDescriptor("NodeKind", PrimitiveKind.STRING)
    override fun deserialize(decoder: Decoder): NodeKind = NodeKind.fromWire(decoder.decodeString())
    override fun serialize(encoder: Encoder, value: NodeKind) { encoder.encodeString(value.wire) }
}

@Serializable data class Point(val x: Double = 0.0, val y: Double = 0.0)

@Serializable
data class WorkflowNode(
    val id: String,
    @Serializable(with = NodeKindSerializer::class) val kind: NodeKind,
    val at: Point = Point(),
    val fields: JsonObject = JsonObject(emptyMap()),
    val schedule: JsonObject? = null,
)

@Serializable
data class WorkflowEdge(
    val id: String,
    val from: String,
    val to: String,
    @kotlinx.serialization.SerialName("type") val type: String = "text",
    val branch: String? = null,
)

@Serializable
data class Graph(
    val nodes: List<WorkflowNode> = emptyList(),
    val edges: List<WorkflowEdge> = emptyList(),
) {
    /** Steps that feed this one, in edge order, each once. */
    fun parentsOf(id: String): List<String> {
        val seen = mutableSetOf<String>()
        return edges.mapNotNull { edge -> if (edge.to == id && seen.add(edge.from)) edge.from else null }
    }
}

@Serializable
data class WorkflowLastRun(val number: Long = 0, val status: String = "", val endedAt: Long? = null)

@Serializable
data class WorkflowLocation(val file: String, val project: String? = null)

@Serializable
data class WorkflowSummary(
    val id: String,
    val title: String = "",
    val revision: Long = 0,
    val updatedAt: Long = 0,
    val createdAt: Long = 0,
    val running: String? = null,
    val lastRun: WorkflowLastRun? = null,
    val location: WorkflowLocation? = null,
) {
    /** Its run waits for an approval. */
    val needsYou: Boolean get() = running == "approval"
}

@Serializable
data class WorkflowDetail(
    val id: String,
    val title: String = "",
    val revision: Long = 0,
    val updatedAt: Long = 0,
    val createdAt: Long = 0,
    val running: String? = null,
    val lastRun: WorkflowLastRun? = null,
    val location: WorkflowLocation? = null,
    val graph: Graph = Graph(),
    val preview: Graph? = null,
) {
    val displayGraph: Graph get() = preview ?: graph
}

/** What the Workflows list's search finds: the [workflows] whose title holds [query] or whose id starts with it; all of them for a blank one. */
fun workflowMatches(workflows: List<WorkflowSummary>, query: String): List<WorkflowSummary> {
    val words = query.trim()
    return if (words.isEmpty()) workflows else workflows.filter { it.title.contains(words, ignoreCase = true) || it.id.startsWith(words) }
}

@Serializable data class WorkflowList(val workflows: List<WorkflowSummary> = emptyList())

@Serializable
data class WorkflowRunSummary(
    val id: String,
    val number: Long = 0,
    val source: String = "",
    val status: String = "",
    val startedAt: Long = 0,
    val endedAt: Long? = null,
    val error: String? = null,
)

@Serializable data class WorkflowRunPage(val runs: List<WorkflowRunSummary> = emptyList(), val hasMore: Boolean = false)

@Serializable
data class WorkflowStep(
    val id: String,
    val supportsActivity: Boolean = false,
    val phase: String? = null,
    val agents: List<String> = emptyList(),
    val canRetry: Boolean? = null,
    val foldedUnder: String? = null,
    val moreStates: Map<String, Int> = emptyMap(),
    val nodeId: String = "",
    val attempt: Int = 1,
    val requestId: String = "",
    val kind: String = "",
    val botId: String? = null,
    val status: String = "",
    val input: String = "",
    val output: String? = null,
    val branch: String? = null,
    val passes: Int = 1,
    val truncated: Boolean = false,
    val error: String? = null,
    val startedAt: Long? = null,
    val endedAt: Long? = null,
    val title: String = "",
)

@Serializable
data class WorkflowRunDetail(
    val id: String,
    val number: Long = 0,
    val source: String = "",
    val status: String = "",
    val startedAt: Long = 0,
    val endedAt: Long? = null,
    val error: String? = null,
    val graph: Graph = Graph(),
    val steps: List<WorkflowStep> = emptyList(),
) {
    // Older hosts omit the flag. Keep their previous retry behavior.
    fun canRetry(step: WorkflowStep): Boolean = step.canRetry ?: (
        source != "claude" && status in setOf("failed", "stopped") && step.status == "failed" &&
            '#' !in step.nodeId && steps.lastOrNull { it.nodeId == step.nodeId }?.id == step.id
        )
}

/** A live `workflow` event. It carries no `rev`; a body that does not parse is ignored. */
data class WorkflowChanged(
    val change: String,
    val workflowId: String,
    val runId: String? = null,
    val stepId: String? = null,
    val enabled: Boolean? = null,
)

private val OPEN_RUN = setOf("running", "approval", "stopping")

/** In-progress workflows first, then most recently updated. */
fun List<WorkflowSummary>.listed(): List<WorkflowSummary> =
    sortedWith(compareByDescending<WorkflowSummary> { it.running in OPEN_RUN }.thenByDescending { it.updatedAt }.thenBy { it.id })

/** List and pinned-row subtitle: Running, Needs you, Done, Failed, Stopped, or none. */
fun WorkflowSummary.statusLabel(): String? {
    fun label(status: String?) = when (status) {
        "running", "stopping" -> "Running"
        "approval" -> "Needs you"
        "done" -> "Done"
        "failed" -> "Failed"
        "lost" -> "Interrupted"
        "stopped" -> "Stopped"
        else -> null
    }
    return label(running) ?: label(lastRun?.status)
}

fun stepStatusLabel(status: String): String = when (status) {
    "running" -> "Running"
    "approval" -> "Needs you"
    "done" -> "Done"
    "failed" -> "Failed"
    "lost" -> "Interrupted"
    "stopped" -> "Stopped"
    "skipped" -> "Skipped"
    else -> status.replaceFirstChar { it.uppercase() }
}

fun runStatusLabel(status: String): String = when (status) {
    "running", "stopping" -> "Running"
    "approval" -> "Needs you"
    else -> stepStatusLabel(status)
}

fun JsonObject.field(key: String): String? = (this[key] as? JsonPrimitive)?.contentOrNull

private fun String?.firstLine(): String? = this?.trim()?.lineSequence()?.firstOrNull { it.isNotBlank() }

/** The kind of a step: Prompt, Agent, Output. Callers pass it through `tr`. */
fun WorkflowNode.stepTitle(): String = when (kind) {
    NodeKind.Trigger -> when (fields.field("trigger")) {
        "schedule" -> "Schedule"
        "webhook" -> "Webhook"
        else -> "Manual"
    }
    NodeKind.Prompt -> "Prompt"
    NodeKind.Agent -> "Agent"
    NodeKind.Condition -> "Condition"
    NodeKind.Approval -> "Approval"
    NodeKind.Output -> "Output"
    else -> "Note"
}

/** What the computer calls a step that has no words of its own (`step_title` in `host/src/workflows/run.rs`). */
private val STEP_TITLES = setOf("Agent", "Approval", "Chat", "Condition", "Manual", "Note", "Notification", "Prompt", "Schedule", "Webhook")

/** A run's step, already translated: a prompt's first line or an approval's question stays as written. */
fun WorkflowStep.shownTitle(tr: (String) -> String): String = if (title in STEP_TITLES) tr(title) else title

/** The bot an agent or a chat output uses. Empty when the step has not chosen one. */
fun WorkflowNode.stepWho(botName: (String) -> String?): String? = when (kind) {
    NodeKind.Agent -> fields.field("botId")?.let(botName)
    NodeKind.Output -> if (fields.field("target") == "chat") fields.field("botId")?.let(botName) else null
    else -> null
}

/** One line under the kind, already translated: the task, the prompt, Manual, the next run, or Notification. The step's own
 *  task, prompt or question stays as written. */
private fun WorkflowNode.previewSummary(tr: (String) -> String): String? {
    val kind = fields.field("previewKind") ?: return null
    return fields.field("label")?.takeIf { it.isNotBlank() } ?: tr(when (kind) {
        "runtime" -> "Determined at runtime"
        "stop" -> "Stop"
        "return" -> "Return"
        "catch" -> "On error"
        else -> stepTitle()
    })
}

fun WorkflowNode.stepSummary(botName: (String) -> String?, schedule: String?, tr: (String) -> String): String = previewSummary(tr) ?: when (kind) {
    NodeKind.Trigger -> when (fields.field("trigger")) {
        "schedule" -> tr(schedule ?: "Schedule")
        "webhook" -> tr("Webhook")
        else -> tr("Manual")
    }
    NodeKind.Agent -> fields.field("task").firstLine()
        ?: tr(if (stepWho(botName) == null) "Choose a bot" else "Do this step with the input.")
    NodeKind.Output -> if (fields.field("target") == "chat") stepWho(botName) ?: tr("Choose a bot") else tr("Notification")
    NodeKind.Prompt -> fields.field("text").firstLine() ?: tr("Prompt")
    NodeKind.Condition -> condition(tr)
    NodeKind.Approval -> fields.field("question").firstLine() ?: tr("Approve this step?")
    else -> ""
}

/** What a condition looks for in its input: "Contains refund", or "Empty". */
private fun WorkflowNode.condition(tr: (String) -> String): String {
    val value = fields.field("value").orEmpty()
    return when (fields.field("op")) {
        "equals" -> tr(if (value.isEmpty()) "Equals" else "Equals {value}")
        "regex" -> tr(if (value.isEmpty()) "Matches" else "Matches {value}")
        "empty" -> tr("Empty")
        else -> tr(if (value.isEmpty()) "Contains" else "Contains {value}")
    }.replace("{value}", value)
}

fun stepSymbol(kind: NodeKind): String = when (kind) {
    NodeKind.Trigger -> "bolt.fill"
    NodeKind.Prompt -> "text.alignleft"
    NodeKind.Agent -> "person.fill"
    NodeKind.Condition -> "arrow.triangle.branch"
    NodeKind.Approval -> "checkmark.seal"
    NodeKind.Output -> "bell.fill"
    NodeKind.Text -> "textformat"
    NodeKind.Note -> "note.text"
    NodeKind.Shape -> "square.on.circle"
    NodeKind.Unknown -> "questionmark"
}
