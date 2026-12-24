import CodyncKit
import SwiftUI

/// Two columns on wide screens, one on a phone.
struct ItemGrid<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        LazyVGrid(columns: [GridItem(.adaptive(minimum: 300), spacing: Space.s10)], spacing: Space.s4) { content }
    }
}

struct AgentCard: View {
    let backend: Backend
    var pinned = false
    var onPin: (() -> Void)?
    let action: () -> Void
    @Environment(BotStore.self) private var model
    @State private var hovering = false

    private var install: AgentSetup? { model.agentSetups.latest(.install, for: backend.id) }

    private var status: String {
        // A failed run says so until the agent is there after all.
        if let phrase = install?.statusPhrase, install?.isLive == true || backend.installed != true { return phrase }
        if !backend.isEnabled { return "Disabled" }
        if backend.installed != true, backend.curated == true { return "Not installed" }
        if backend.needsNode { return "Needs Node.js" }
        if backend.installed != true { return "Sets up on first use" }
        return backend.signedIn == false ? "Not signed in" : "Installed"
    }

    var body: some View {
        Button(action: action) {
            VStack(spacing: Space.s12) {
                AgentIcon(registry: backend.registry ?? backend.id, size: 34)
                    .frame(width: 64, height: 64)
                    .background(Palette.bubbleAgent, in: RoundedRectangle(cornerRadius: Radius.tile(64), style: .continuous))
                VStack(spacing: Space.s2) {
                    Text(backend.name).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.text).lineLimit(1)
                    HStack(spacing: Space.s6) {
                        if install?.state == .running {
                            ThinkingOrb(size: 11, color: Palette.secondary).accessibilityHidden(true)
                        } else if install?.state == .needsInput {
                            Image(systemName: "exclamationmark.bubble.fill").font(.caption2).foregroundStyle(Palette.attention).accessibilityHidden(true)
                        }
                        Text(L10n.tr(status))
                            .font(.caption)
                            .foregroundStyle(Palette.secondary)
                            .lineLimit(1)
                    }
                }
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, Space.s16)
            .padding(.horizontal, Space.s10)
            .background(hovering ? Palette.bubbleAgent : Palette.surface, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
        }
        .buttonStyle(PressScale())
        .onHover { h in withAnimation(Motion.hover) { hovering = h } }
        .help(backend.name)
        .overlay(alignment: .topTrailing) {
            if let onPin {
                Button(action: onPin) {
                    Image(systemName: pinned ? "pin.fill" : "pin")
                        .font(.caption.weight(.medium))
                        .foregroundStyle(pinned ? Palette.accentFill : Palette.tertiary)
                        .padding(Space.s8)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(L10n.tr(pinned ? "Unpin agent" : "Pin agent"))
                .help(L10n.tr(pinned ? "Unpin agent" : "Pin agent"))
            }
        }
    }
}

struct MarketRow<Icon: View>: View {
    let title: String
    let subtitle: String
    let added: Bool
    var busy = false
    var addLabel = "Add"
    /// The whole row opens the item's details; without it the row does what its button does.
    var open: (() -> Void)?
    @ViewBuilder let icon: Icon
    let add: () -> Void
    @State private var hovering = false

    private var rowAction: (() -> Void)? { open ?? (added || busy ? nil : add) }

    var body: some View {
        HStack(spacing: Space.s14) {
            icon.frame(width: 46, height: 46)
            VStack(alignment: .leading, spacing: Space.s2) {
                Text(L10n.tr(title)).font(.body.weight(.medium)).foregroundStyle(Palette.text).lineLimit(1)
                Text(L10n.tr(subtitle)).font(.subheadline).foregroundStyle(Palette.secondary).lineLimit(1)
            }
            Spacer(minLength: Space.s8)
            if busy {
                ThinkingOrb(size: 18, color: Palette.secondary).frame(width: 60)
            } else if added {
                Label(L10n.tr("Added"), systemImage: "checkmark")
                    .labelStyle(.iconOnly)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.secondary)
                    .frame(width: 60)
                    .accessibilityLabel(L10n.tr("Added"))
            } else {
                Button(L10n.tr(addLabel), action: add)
                    .buttonStyle(.plain)
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(Palette.text)
                    .padding(.horizontal, Space.s16)
                    .padding(.vertical, Space.s8)
                    .background(Palette.bubbleAgent, in: Capsule())
            }
        }
        .padding(.horizontal, Space.s12)
        .padding(.vertical, Space.s10)
        .background(hovering && rowAction != nil ? Palette.field : .clear, in: RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
        .contentShape(RoundedRectangle(cornerRadius: Radius.l, style: .continuous))
        .onTapGesture { rowAction?() }
        .accessibilityAddTraits(rowAction == nil ? [] : .isButton)
        .onHover { h in withAnimation(Motion.hover) { hovering = h } }
    }
}

/// Placeholder rows while a list loads, shaped like the real ones.
struct SkeletonGrid: View {
    @State private var dim = false

    var body: some View {
        VStack(alignment: .leading, spacing: Space.s8) {
            Text(L10n.tr("Loading…")).font(.footnote).foregroundStyle(Palette.secondary)
            rows
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(L10n.tr("Loading…"))
    }

    private var rows: some View {
        ItemGrid {
            ForEach(0..<4, id: \.self) { _ in
                HStack(spacing: Space.s14) {
                    RoundedRectangle(cornerRadius: Radius.tile(46), style: .continuous).frame(width: 46, height: 46)
                    VStack(alignment: .leading, spacing: Space.s8) {
                        Capsule().frame(width: 120, height: 12)
                        Capsule().frame(width: 190, height: 10)
                    }
                    Spacer()
                }
                .foregroundStyle(Palette.bubbleAgent)
                .padding(.horizontal, Space.s12)
                .padding(.vertical, Space.s10)
            }
        }
        .opacity(dim ? 0.5 : 1)
        .animation(.easeInOut(duration: 0.9).repeatForever(), value: dim)
        .onAppear { dim = true }
    }
}

/// A service's logo from its website favicon, on a white tile; its initial otherwise.
struct ServiceLogo: View {
    let website: String?
    /// The service's own domain when it's known (a login's site), even github.com.
    var site: String?
    let name: String
    /// MCP Registry names are reverse-DNS ("com.notion/mcp"): the owner's domain.
    var registryName: String?
    var size: CGFloat = 46

    private var domain: String? {
        if let site { return site }
        if let website, let host = URL(string: website)?.host(), host != "github.com" { return host }
        guard let owner = registryName?.split(separator: "/").first else { return nil }
        let labels = owner.split(separator: ".")
        // io.github.<user> is a GitHub account, not the service's own site.
        guard labels.count >= 2, !(labels[0] == "io" && labels[1] == "github") else {
            return name.localizedCaseInsensitiveContains("github") ? "github.com" : nil
        }
        return "\(labels[1]).\(labels[0])"
    }

    private var faviconURL: URL? {
        domain.flatMap { URL(string: "https://www.google.com/s2/favicons?domain=\($0)&sz=128") }
    }

    var body: some View {
        let shape = RoundedRectangle(cornerRadius: Radius.tile(size), style: .continuous)
        ZStack {
            shape.fill(Palette.bubbleAgent)
            Text(name.first.map { String($0).uppercased() } ?? "?")
                .font(.system(size: size * 0.4, weight: .semibold, design: .rounded))
                .foregroundStyle(Palette.text)
            if let faviconURL {
                AsyncImage(url: faviconURL) { phase in
                    if let image = phase.image {
                        ZStack {
                            shape.fill(Palette.white)
                            image.resizable().interpolation(.high).scaledToFit().padding(size * 0.2)
                        }
                    }
                }
            }
        }
        .frame(width: size, height: size)
        .clipShape(shape)
    }
}

struct TileIcon: View {
    let systemName: String

    var body: some View {
        RoundedRectangle(cornerRadius: Radius.tile(46), style: .continuous)
            .fill(Palette.bubbleAgent)
            .overlay(Image(systemName: systemName).font(.system(size: 18, weight: .medium)).foregroundStyle(Palette.text))
    }
}

struct SkillGlyph: View {
    var body: some View {
        RoundedRectangle(cornerRadius: Radius.tile(46), style: .continuous)
            .fill(Palette.bubbleAgent)
            .overlay(Image(systemName: "book.pages").foregroundStyle(Palette.text))
    }
}

/// Text that opens a web page (replaces the system `Link`).
struct WebLink: View {
    let title: String
    let url: URL
    /// Runs as the page opens (an analytics event).
    let opened: () -> Void
    @Environment(\.openURL) private var openURL

    init(_ title: String, url: URL, opened: @escaping () -> Void = {}) {
        self.title = title
        self.url = url
        self.opened = opened
    }

    var body: some View {
        Button(L10n.tr(title)) {
            opened()
            openURL(url)
        }
            .buttonStyle(.plain)
            .foregroundStyle(Palette.text)
            .underline()
            .help(url.absoluteString)
    }
}
