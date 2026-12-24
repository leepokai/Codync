import CodyncKit

/// The two rows below *Compact while idle* while it is on (`CompactionPicker`'s menu): how long the chat is idle first,
/// and from what size on. Each shows its value under its name and opens the recommended one with the reason, the listed
/// ones (what one costs is said before it's picked) and one the user types.
struct IdleCompactionRows {
    let advice: IdleAdvice
    /// The sizes the bot's window holds; nil until its agent has told it.
    let sizes: TokenRange?
    let time: IdleChoice
    let size: IdleChoice
    let setTime: (IdleChoice) -> Void
    let setSize: (IdleChoice) -> Void
    /// Asks for a time (minutes) or a size (thousands of tokens), from the one in use.
    let typeTime: () -> Void
    let typeSize: () -> Void

    var items: [MenuItem] {
        [row("Idle time", advice.timeText(time), [recommendedTime] + listedTimes + [customTime]),
         row("Chat size", advice.sizeText(size), [recommendedSize] + listedSizes)]
    }

    private func row(_ title: String, _ value: String, _ submenu: [MenuItem]) -> MenuItem {
        var row = MenuItem(title, submenu: submenu)
        row.detail = value
        return row
    }

    private var recommendedTime: MenuItem {
        MenuItem(advice.timeText(.recommended), selected: time == .recommended, verbatim: true, detail: L10n.tr(advice.time.reason)) {
            setTime(.recommended)
        }
    }

    private var recommendedSize: MenuItem {
        MenuItem(advice.sizeText(.recommended), selected: size == .recommended, verbatim: true, detail: L10n.tr(advice.size.reason)) {
            setSize(.recommended)
        }
    }

    /// Each run of times that cost the same starts after a divider, under a line saying what they cost.
    private var listedTimes: [MenuItem] {
        let presets = advice.minutes.presets
        return presets.indices.flatMap { index -> [MenuItem] in
            let minutes = presets[index]
            let cost = advice.cost(minutes: minutes)
            let starts = index == 0 || cost != advice.cost(minutes: presets[index - 1])
            let pick = MenuItem(IdleAdvice.label(minutes: minutes), selected: time == .own(minutes), divider: starts && cost == nil, verbatim: true) {
                setTime(.own(minutes))
            }
            guard starts, let cost else { return [pick] }
            return [MenuItem(cost, divider: true, enabled: false) {}, pick]
        }
    }

    private var customTime: MenuItem {
        let own = time.value.map { !advice.minutes.presets.contains($0) } ?? false
        return MenuItem("Custom time…", selected: own, divider: true, action: typeTime)
    }

    private var listedSizes: [MenuItem] {
        guard let sizes else { return [MenuItem("Sizes show after the bot's next reply", divider: true, enabled: false) {}] }
        let own = size.value.map { !sizes.presets.contains($0) } ?? false
        return sizes.presets.enumerated().map { index, tokens in
            MenuItem(CompactionThreshold.size(tokens), selected: size == .own(tokens), divider: index == 0, verbatim: true,
                     detail: advice.cost(tokens: tokens).map { L10n.tr($0) }) { setSize(.own(tokens)) }
        } + [MenuItem("Custom size…", selected: own, divider: true, action: typeSize)]
    }
}
