import Foundation

/// English sentences the phone shows for a step. Callers pass them through `L10n.tr`.
public enum WorkflowCopy {
    /// `Run {number}` is shorter than the phrases `L10n` interpolates, so the number is filled here.
    public static func runTitle(_ number: Int64) -> String {
        L10n.tr("Run {number}").replacingOccurrences(of: "{number}", with: String(number))
    }

    public static func status(_ status: String?) -> String? {
        return switch status {
        case "running": "Running"
        case "approval": "Needs you"
        case "stopping": "Stopping"
        case "done": "Done"
        case "failed": "Failed"
        case "lost": "Interrupted"
        case "stopped": "Stopped"
        case "skipped": "Skipped"
        case nil: nil
        default: status
        }
    }

    /// The kind of a step: Prompt, Agent, Output. Callers pass it through `L10n.tr`.
    public static func kind(_ node: WorkflowNode) -> String {
        return switch node.kind {
        case .trigger:
            switch node.string("trigger") {
            case "schedule": "Schedule"
            case "webhook": "Webhook"
            default: "Manual"
            }
        case .prompt: "Prompt"
        case .agent: "Agent"
        case .condition: "Condition"
        case .approval: "Approval"
        case .output: "Output"
        case .text, .note, .shape: "Note"
        case let .unknown(raw): raw
        }
    }

    /// The bot an agent or a chat output uses. Empty when the step has not chosen one.
    public static func who(_ node: WorkflowNode, botName: (String) -> String?) -> String? {
        return switch node.kind {
        case .agent: namedBot(node.string("botId"), botName: botName)
        case .output where node.string("target") == "chat": namedBot(node.string("botId"), botName: botName)
        default: nil
        }
    }

    /// Kind, with the bot after it: already translated, so a name is not looked up as a phrase.
    public static func heading(_ node: WorkflowNode, botName: (String) -> String?) -> String {
        let label = L10n.tr(kind(node))
        guard let name = who(node, botName: botName) else { return label }
        return "\(label) · \(name)"
    }

    /// The line under the heading, already translated: the step's own task, prompt or question stays as written.
    public static func summary(_ node: WorkflowNode, botName: (String) -> String?, schedule: String?, tr: (String) -> String = { L10n.tr($0) }) -> String {
        if !node.string("previewKind").isEmpty {
            let label = node.string("label")
            if !label.isEmpty { return label }
            switch node.string("previewKind") {
            case "runtime": return tr("Determined at runtime")
            case "stop": return tr("Stop")
            case "return": return tr("Return")
            case "catch": return tr("On error")
            default: return tr(kind(node))
            }
        }
        return switch node.kind {
        case .trigger:
            switch node.string("trigger") {
            case "schedule": tr(schedule ?? "Schedule")
            case "webhook": tr("Webhook")
            default: tr("Manual")
            }
        case .agent:
            if let task = firstLine(node.string("task")) {
                task
            } else if who(node, botName: botName) == nil {
                tr("Choose a bot")
            } else {
                tr("Do this step with the input.")
            }
        case .output:
            if node.string("target") == "chat" {
                who(node, botName: botName) ?? tr("Choose a bot")
            } else {
                tr("Notification")
            }
        case .prompt:
            firstLine(node.string("text")) ?? tr("Prompt")
        case .condition:
            tr(condition(node))
        case .approval:
            firstLine(node.string("question")) ?? tr("Approve this step?")
        default:
            tr(kind(node))
        }
    }

    public static func symbol(_ kind: WorkflowNodeKind) -> String {
        return switch kind {
        case .trigger: "bolt.fill"
        case .prompt: "text.alignleft"
        case .agent: "person.fill"
        case .condition: "arrow.triangle.branch"
        case .approval: "checkmark.seal"
        case .output: "bell.fill"
        case .text, .note, .shape: "note.text"
        case .unknown: "questionmark"
        }
    }

    public static func duration(from start: Int64, to end: Int64) -> String {
        AppFormat.length(seconds: max(0, (end - start) / 1000))
    }

    private static func namedBot(_ id: String, botName: (String) -> String?) -> String? {
        let trimmed = id.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        return botName(trimmed)
    }

    private static func condition(_ node: WorkflowNode) -> String {
        let value = node.string("value")
        return switch node.string("op") {
        case "equals": value.isEmpty ? "Equals" : "Equals \(value)"
        case "regex": value.isEmpty ? "Matches" : "Matches \(value)"
        case "empty": "Empty"
        default: value.isEmpty ? "Contains" : "Contains \(value)"
        }
    }

    private static func firstLine(_ text: String) -> String? {
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return nil }
        return trimmed.split(whereSeparator: \.isNewline).first.map(String.init)
    }
}
