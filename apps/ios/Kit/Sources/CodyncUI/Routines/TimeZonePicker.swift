import CodyncKit
import SwiftUI

/// Every IANA time zone with its current GMT offset, narrowed as you type; picking one closes it.
struct TimeZonePicker: View {
    let selection: String
    let onPick: (String) -> Void
    @State private var query = ""
    private static let top = "top"

    var body: some View {
        VStack(spacing: 0) {
            ModalHeader("Time zone")
            SearchField("Search time zones", text: $query)
                .padding(.horizontal, Space.s20)
                .padding(.bottom, Space.s12)
            ScrollViewReader { proxy in
                ScrollView {
                    let zones = TimeZones.search(query)
                    VStack(spacing: 0) {
                        Color.clear.frame(height: 0).id(Self.top)
                        if zones.isEmpty {
                            Text(L10n.tr("No matching time zones")).foregroundStyle(Palette.secondary).padding(.top, Space.s8)
                        }
                        LazyVStack(alignment: .leading, spacing: 0) {
                            ForEach(zones, id: \.self) { zone in
                                row(zone)
                                if zone != zones.last { Hairline().padding(.horizontal, Space.s16) }
                            }
                        }
                        .background(Palette.surface, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
                    }
                    .padding(.horizontal, Space.s20)
                    .padding(.bottom, Space.s20)
                }
                .scrollDismissesKeyboard(.interactively)
                .onAppear { proxy.scrollTo(selection, anchor: .center) }
                // A shorter list from a deep scroll position would otherwise show blank.
                .onChange(of: query) { proxy.scrollTo(Self.top, anchor: .top) }
            }
        }
        .font(.body)
        .background(Palette.background)
    }

    private func row(_ zone: String) -> some View {
        Button { onPick(zone) } label: {
            HStack(spacing: Space.s10) {
                Text(zone).foregroundStyle(Palette.text).lineLimit(1)
                Spacer(minLength: Space.s8)
                Text(TimeZones.offset(zone)).foregroundStyle(Palette.secondary)
                Image(systemName: "checkmark").font(.callout.weight(.semibold)).foregroundStyle(Palette.accent)
                    .opacity(zone == selection ? 1 : 0)
            }
            .padding(.horizontal, Space.s16)
            .padding(.vertical, Space.s14)
            .contentShape(Rectangle())
        }
        .buttonStyle(PressScale())
        .accessibilityAddTraits(zone == selection ? .isSelected : [])
    }
}
