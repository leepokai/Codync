import CodyncKit
import SwiftUI
import UIKit

// Codync's own controls. Never use the stock ones (Picker, .switch toggles,
// Form/List styling, confirmationDialog/alert, ProgressView, DisclosureGroup,
// .bordered buttons, swipeActions): build from these instead (CardForm, CardSection, Hairline and Spinner
// are in CodyncKit, for the share extension).
// Menus are the one exception: `DropdownMenu`/`ChoicePicker` open the system `Menu` and
// `.contextActions` the system `contextMenu`. A hand-built overlay anchored by global
// frame lands in the wrong place (sheets, scroll views, the composer).
// Anything with a background fill gets no border line.

// MARK: - Switch

/// On/off switch: label on the left, a flat capsule track on the right.
public struct CodyncSwitch: ToggleStyle {
    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        SwitchBody(configuration: configuration)
    }

    private struct SwitchBody: View {
        let configuration: Configuration
        @Environment(\.accessibilityReduceMotion) private var reduceMotion
        @Environment(\.isEnabled) private var isEnabled

        var body: some View {
            Button {
                withAnimation(Motion.reduced(Motion.hover, reduceMotion)) { configuration.isOn.toggle() }
            } label: {
                HStack(spacing: Space.s12) {
                    configuration.label
                    Spacer(minLength: 0)
                    Capsule()
                        .fill(configuration.isOn ? Palette.accentFill : Palette.bubbleUser)
                        .frame(width: 34, height: 20)
                        .overlay(alignment: configuration.isOn ? .trailing : .leading) {
                            // Black and white: the knob takes the opposite ink of an on track.
                            Circle().fill(configuration.isOn ? Palette.onAccent : Palette.white).padding(Space.s2)
                        }
                }
                .contentShape(Rectangle())
                .opacity(isEnabled ? 1 : 0.4)
            }
            .buttonStyle(.plain)
            .accessibilityRepresentation { Toggle(isOn: configuration.$isOn) { configuration.label } }
        }
    }
}

public extension ToggleStyle where Self == CodyncSwitch {
    static var codync: CodyncSwitch { CodyncSwitch() }
}

// MARK: - Buttons

/// The filled call-to-action: accent capsule with press feedback.
public struct PrimaryButtonStyle: ButtonStyle {
    public init() {}

    public func makeBody(configuration: Configuration) -> some View {
        StyledButton(configuration: configuration, fill: Palette.accentFill, foreground: Palette.onAccent)
    }
}

/// A quieter filled button next to a primary one.
public struct SecondaryButtonStyle: ButtonStyle {
    /// A small pill, for a row that holds its buttons beside its text (`WordsRow`).
    var compact = false

    public init(compact: Bool = false) { self.compact = compact }

    public func makeBody(configuration: Configuration) -> some View {
        StyledButton(configuration: configuration, fill: Palette.bubbleUser, foreground: Palette.text, compact: compact)
    }
}

private struct StyledButton: View {
    let configuration: ButtonStyleConfiguration
    let fill: Color
    let foreground: Color
    var compact = false
    @Environment(\.isEnabled) private var isEnabled

    var body: some View {
        configuration.label
            .font(compact ? .footnote.weight(.medium) : .body.weight(.medium))
            // Words too long for the button go onto another line: what a button does is never cut short.
            .multilineTextAlignment(.center)
            .foregroundStyle(foreground)
            .padding(.horizontal, compact ? Space.s12 : Space.s20)
            .padding(.vertical, compact ? Space.s6 : Space.s12)
            .background(fill, in: Capsule())
            .opacity(isEnabled ? (configuration.isPressed ? 0.85 : 1) : 0.4)
            .scaleEffect(configuration.isPressed ? Motion.pressScale : 1)
            .animation(Motion.press, value: configuration.isPressed)
            .contentShape(Capsule())
    }
}

public extension ButtonStyle where Self == PrimaryButtonStyle {
    static var primary: PrimaryButtonStyle { PrimaryButtonStyle() }
}

public extension ButtonStyle where Self == SecondaryButtonStyle {
    static var secondary: SecondaryButtonStyle { SecondaryButtonStyle() }
    static var compactSecondary: SecondaryButtonStyle { SecondaryButtonStyle(compact: true) }
}

// MARK: - Menus

/// Picks one value: shows the current choice in a pill with a chevron, opens the system menu. As wide as its value,
/// which takes a second line rather than more than the width there is.
public struct ChoicePicker<ID: Hashable>: View {
    @Binding var selection: ID
    let options: [(id: ID, label: String)]
    /// Shows the options as they are, never translated: names.
    let verbatim: Bool
    /// A line under each option in the menu.
    var detail: ((ID) -> String)?
    /// What the pill says, where that isn't the whole label of its choice.
    var shown: String?
    /// Whether an option can be picked now.
    var isEnabled: (ID) -> Bool

    public init(selection: Binding<ID>, options: [(id: ID, label: String)], verbatim: Bool = false, detail: ((ID) -> String)? = nil,
                shown: String? = nil, isEnabled: @escaping (ID) -> Bool = { _ in true }) {
        _selection = selection
        self.options = options
        self.verbatim = verbatim
        self.detail = detail
        self.shown = shown
        self.isEnabled = isEnabled
    }

    public var body: some View {
        let current = shown ?? items.first { $0.selected == true }?.shownTitle() ?? L10n.tr("Choose")
        DropdownMenu { items } label: {
            HStack(spacing: Space.s6) {
                Text(current).lineLimit(2).multilineTextAlignment(.leading)
                Image(systemName: "chevron.down").font(.caption2.weight(.semibold)).foregroundStyle(Palette.secondary)
            }
            .font(.body)
            .foregroundStyle(Palette.text)
            .outlinedPill()
        }
        .help(current)
    }

    var items: [MenuItem] {
        options.map { option in
            MenuItem(option.label, selected: option.id == selection, verbatim: verbatim,
                     detail: detail.map { L10n.tr($0(option.id)) }, enabled: isEnabled(option.id)) { selection = option.id }
        }
    }
}

/// Picks one of a few values side by side, or one under the other where a label's longest word has no room in its part:
/// the replacement for `.segmented` (Android `SegmentedChoice`).
public struct SegmentedChoice<ID: Hashable>: View {
    @Binding var selection: ID
    let options: [(id: ID, label: String)]
    @Namespace private var thumb
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var textSize

    public init(selection: Binding<ID>, options: [(id: ID, label: String)]) {
        _selection = selection
        self.options = options
    }

    /// How wide the longest word of the labels is: a text tells no layout.
    private var longestWord: CGFloat {
        let traits = UITraitCollection(preferredContentSizeCategory: UIContentSizeCategory(textSize))
        let size = UIFont.preferredFont(forTextStyle: .subheadline, compatibleWith: traits).pointSize
        let font = UIFont.systemFont(ofSize: size, weight: .medium)
        return options.flatMap { L10n.tr($0.label).words }.map { ($0 as NSString).size(withAttributes: [.font: font]).width }.max() ?? 0
    }

    public var body: some View {
        // Capsules, as long as a label takes one line.
        let shape = RoundedRectangle(cornerRadius: Radius.xl - Space.s2, style: .continuous)
        SegmentParts(least: longestWord + 2 * Space.s4) {
            ForEach(options, id: \.id) { option in
                let on = option.id == selection
                Button {
                    withAnimation(Motion.reduced(Motion.morph, reduceMotion)) { selection = option.id }
                } label: {
                    Text(L10n.tr(option.label))
                        .font(.subheadline.weight(.medium))
                        .foregroundStyle(on ? Palette.text : Palette.secondary)
                        .multilineTextAlignment(.center)
                        .padding(.horizontal, Space.s4)
                        .padding(.vertical, Space.s8)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .background {
                            if on {
                                shape.fill(Palette.background).matchedGeometryEffect(id: "thumb", in: thumb)
                            }
                        }
                        .contentShape(shape)
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
        .padding(Space.s2)
        .background(Palette.bubbleUser, in: RoundedRectangle(cornerRadius: Radius.xl, style: .continuous))
    }
}

/// `SegmentedChoice`'s labels in equal parts of the width, all as tall as the one that takes the most lines: beside one
/// another, or one under the other where a part would be narrower than `least`.
private struct SegmentParts: Layout {
    let least: CGFloat
    private let gap = Space.s2

    private struct Plan {
        let stacked: Bool
        let part: CGSize

        func origin(of index: Int, gap: CGFloat) -> CGPoint {
            stacked ? CGPoint(x: 0, y: (part.height + gap) * CGFloat(index)) : CGPoint(x: (part.width + gap) * CGFloat(index), y: 0)
        }
    }

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache _: inout ()) -> CGSize {
        let plan = plan(proposal.width, subviews)
        let last = plan.origin(of: max(subviews.count - 1, 0), gap: gap)
        return CGSize(width: last.x + plan.part.width, height: last.y + plan.part.height)
    }

    func placeSubviews(in bounds: CGRect, proposal _: ProposedViewSize, subviews: Subviews, cache _: inout ()) {
        let plan = plan(bounds.width, subviews)
        for (index, label) in subviews.enumerated() {
            let origin = plan.origin(of: index, gap: gap)
            label.place(at: CGPoint(x: bounds.minX + origin.x, y: bounds.minY + origin.y), proposal: ProposedViewSize(plan.part))
        }
    }

    private func plan(_ width: CGFloat?, _ labels: Subviews) -> Plan {
        let count = CGFloat(labels.count)
        let share = width.map { ($0 - gap * (count - 1)) / count } ?? labels.map { $0.sizeThatFits(.unspecified).width }.max() ?? 0
        let stacked = share < least
        let part = max(0, stacked ? width ?? share : share)
        return Plan(stacked: stacked, part: CGSize(width: part, height: labels.map { $0.sizeThatFits(ProposedViewSize(width: part, height: nil)).height }.max() ?? 0))
    }
}

private extension String {
    var words: [String] {
        var found: [String] = []
        enumerateSubstrings(in: startIndex..., options: .byWords) { word, _, _, _ in word.map { found.append($0) } }
        return found
    }
}

/// Grok Bot's page tabs: plain labels, the chosen one on a light capsule.
public struct TabChoice<ID: Hashable>: View {
    @Binding var selection: ID
    let options: [(id: ID, label: String)]
    @Namespace private var pill
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(selection: Binding<ID>, options: [(id: ID, label: String)]) {
        _selection = selection
        self.options = options
    }

    public var body: some View {
        // Labels too long for the width shrink a little, then scroll, rather than cut one short.
        ViewThatFits(in: .horizontal) {
            tabs(small: false)
            tabs(small: true)
            ScrollView(.horizontal) { tabs(small: false) }
                .scrollIndicators(.hidden)
        }
    }

    private func tabs(small: Bool) -> some View {
        HStack(spacing: Space.s2) {
            ForEach(options, id: \.id) { option in
                let on = option.id == selection
                Button {
                    withAnimation(Motion.reduced(Motion.morph, reduceMotion)) { selection = option.id }
                } label: {
                    Text(L10n.tr(option.label))
                        .font(small ? .footnote : .subheadline)
                        .foregroundStyle(on ? Palette.text : Palette.secondary)
                        .lineLimit(1)
                        .padding(.horizontal, small ? Space.s10 : Space.s12)
                        .padding(.vertical, Space.s6)
                        .background {
                            if on { Capsule().fill(Palette.bubbleAgent).matchedGeometryEffect(id: "pill", in: pill) }
                        }
                        .contentShape(Capsule())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }
}

/// A list of choices, one per row with a checkmark: the replacement for `.inline` pickers.
public struct ChoiceList<ID: Hashable>: View {
    @Binding var selection: ID
    let options: [(id: ID, label: String, detail: String?)]
    /// Those that can't be picked: their detail says why.
    let disabled: Set<ID>

    public init(selection: Binding<ID>, options: [(id: ID, label: String, detail: String?)], disabled: Set<ID> = []) {
        _selection = selection
        self.options = options
        self.disabled = disabled
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: Space.s14) {
            ForEach(options, id: \.id) { option in
                Button { selection = option.id } label: {
                    HStack(spacing: Space.s10) {
                        VStack(alignment: .leading, spacing: Space.s2) {
                            Text(L10n.tr(option.label)).foregroundStyle(Palette.text).opacity(disabled.contains(option.id) ? 0.4 : 1)
                            if let detail = option.detail, !detail.isEmpty {
                                Text(L10n.tr(detail)).font(.subheadline).foregroundStyle(Palette.secondary)
                            }
                        }
                        Spacer(minLength: Space.s8)
                        Image(systemName: "checkmark")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(Palette.text)
                            .opacity(option.id == selection ? 1 : 0)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(disabled.contains(option.id))
                .accessibilityAddTraits(option.id == selection ? .isSelected : [])
            }
        }
    }
}

/// Label on the left, value on the right, or under it where both don't fit: the replacement for `LabeledContent`.
public struct ValueRow<Value: View>: View {
    let label: String
    let detail: String?
    let value: Value

    public init(_ label: String, detail: String? = nil, @ViewBuilder value: () -> Value) {
        self.label = label
        self.detail = detail
        self.value = value()
    }

    public init(_ label: String, detail: String? = nil, value: String) where Value == Text {
        self.label = label
        self.detail = detail
        self.value = Text(L10n.tr(value))
    }

    public var body: some View {
        WordsRow {
            Text(L10n.tr(label)).foregroundStyle(Palette.text)
            if let detail {
                Text(L10n.tr(detail))
                    .font(.caption)
                    .foregroundStyle(Palette.secondary)
                    .lineSpacing(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
        } beside: {
            value.foregroundStyle(Palette.secondary)
        }
    }
}

/// A search box: the replacement for `.searchable`.
public struct SearchField: View {
    let prompt: String
    @Binding var text: String
    /// Puts the cursor in the field as it appears.
    let autoFocus: Bool
    @FocusState private var focused: Bool

    public init(_ prompt: String = "Search", text: Binding<String>, autoFocus: Bool = false) {
        self.prompt = prompt
        _text = text
        self.autoFocus = autoFocus
    }

    public var body: some View {
        HStack(spacing: Space.s8) {
            Image(systemName: "magnifyingglass").foregroundStyle(Palette.secondary)
            TextField(L10n.tr(prompt), text: $text).textFieldStyle(.plain).plainTextInput()
                .focused($focused)
                .onAppear { if autoFocus { focused = true } }
            if !text.isEmpty {
                Button { text = "" } label: {
                    Image(systemName: "xmark.circle.fill").foregroundStyle(Palette.tertiary)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(L10n.tr("Clear search"))
            }
        }
        .font(.body)
        .padding(.horizontal, Space.s14)
        .padding(.vertical, Space.s10)
        .background(Palette.bubbleAgent, in: Capsule())
    }
}

/// A row that expands to show more: the replacement for `DisclosureGroup`.
public struct Disclosure<Label: View, Content: View>: View {
    @Binding var isExpanded: Bool
    let label: Label
    let content: Content
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    public init(isExpanded: Binding<Bool>, @ViewBuilder content: () -> Content, @ViewBuilder label: () -> Label) {
        _isExpanded = isExpanded
        self.content = content()
        self.label = label()
    }

    public var body: some View {
        VStack(alignment: .leading, spacing: Space.s8) {
            Button {
                withAnimation(Motion.reduced(Motion.layout, reduceMotion)) { isExpanded.toggle() }
            } label: {
                HStack(spacing: Space.s6) {
                    label
                    Spacer(minLength: Space.s8)
                    Image(systemName: "chevron.right")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(Palette.secondary)
                        .rotationEffect(.degrees(isExpanded ? 90 : 0))
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityValue(L10n.tr(isExpanded ? "Expanded" : "Collapsed"))
            if isExpanded { content }
        }
    }
}

/// A chip's label in a row of chips (a chat's model chip, New thread's bot and model): what it shows, then a small
/// chevron, in secondary ink.
struct ChipLabel<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        HStack(spacing: Space.s4) {
            content
            Image(systemName: "chevron.down").font(.system(size: 9, weight: .semibold)).foregroundStyle(Palette.tertiary)
        }
        .font(.subheadline)
        .foregroundStyle(Palette.secondary)
        .lineLimit(1)
        .padding(.horizontal, Space.s8)
        .frame(minHeight: 34)
        .contentShape(Rectangle())
    }
}

// MARK: - Shared bits

extension View {
    /// The value pill: a filled rounded box, no border.
    /// A value in an outlined pill, like ChatGPT's settings dropdowns (outline or fill, never both).
    func outlinedPill() -> some View {
        pill(fill: .clear)
            .overlay(RoundedRectangle(cornerRadius: Radius.s, style: .continuous).strokeBorder(Palette.border))
    }

    func pill(fill: Color = Palette.background) -> some View {
        padding(.horizontal, 12)
            .padding(.vertical, Space.s8)
            .background(fill, in: RoundedRectangle(cornerRadius: Radius.s, style: .continuous))
    }

    /// Grok Bot's list cards (routines, the computer switch): an outline on the page, no fill. `dashed` for what
    /// is there only until it happens (a bot's follow-up).
    func outlinedCard(vertical: CGFloat = 12, dashed: Bool = false) -> some View {
        padding(.horizontal, 14)
            .padding(.vertical, vertical)
            .frame(maxWidth: .infinity, alignment: .leading)
            .overlay(CardOutline(dashed: dashed))
    }
}

/// The value of a settings row whose menu isn't a plain choice (`ChoicePicker`), in the same outlined pill: `value` as it is.
struct MenuValueLabel: View {
    let value: String
    var icon: String?

    init(_ value: String, icon: String? = nil) {
        self.value = value
        self.icon = icon
    }

    var body: some View {
        HStack(spacing: Space.s6) {
            if let icon { Image(systemName: icon).font(.footnote) }
            Text(verbatim: value).lineLimit(1)
            Image(systemName: "chevron.down").font(.caption2.weight(.semibold)).foregroundStyle(Palette.secondary)
        }
        .foregroundStyle(Palette.text)
        .outlinedPill()
    }
}
