import SwiftUI
import NotchCore

/// "Send these notes?" under the band: what will be sent and exactly where, then one button that
/// names the action. After the click it holds five seconds with a visible Cancel, then shows how
/// it went. Plain colors from the notch's own palette; no motion beyond a fade.
struct OfferView: View {
    @ObservedObject var model: NotchModel
    let ink: Color
    let dim: Color
    @Environment(\.emberText) private var emberText
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var copy: Copy { model.copy }
    private var agent: OfferAgent? { model.offers }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            header
            switch model.offer.phase {
            case .offering(let offer): offering(offer, note: nil)
            case .changed(let offer): offering(offer, note: copy.offerChanged)
            case .holding(let offer, let retry, let until): holding(offer, retry: retry, until: until)
            case .sending: status(copy.offerSending, working: true)
            case .done(let reply): done(reply)
            case .lost: lost
            case nil: EmptyView()
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 8)
        .padding(.bottom, 14)
        .frame(width: model.shapeSize.width, alignment: .leading)
        .fixedSize(horizontal: false, vertical: true)
        .background(GeometryReader { Color.clear.preference(key: OfferHeight.self, value: $0.size.height) })
        .accessibilityElement(children: .contain)
    }

    // MARK: Pieces

    private var header: some View {
        HStack(spacing: 6) {
            Image(systemName: "envelope.fill").font(.system(size: 11, weight: .semibold)).foregroundStyle(ember)
                .accessibilityHidden(true)
            Text(heading).font(.system(size: 13, weight: .semibold)).foregroundStyle(ink).lineLimit(1)
                .accessibilityAddTraits(.isHeader)
            Spacer(minLength: 0)
            if closable {
                Button { agent?.dismiss() } label: {
                    Image(systemName: "xmark").font(.system(size: 9, weight: .bold)).foregroundStyle(dim)
                        .frame(width: 22, height: 22).contentShape(Rectangle())
                }
                .buttonStyle(PressStyle())
                .keyboardShortcut(.cancelAction)
                .accessibilityLabel(copy.offerClose)
            }
        }
    }

    /// The question only while the person still has to decide (also when what was shown changed).
    /// From the click on, and in every result, it is a plain label: a "Send these notes?" above
    /// "Sent" would say two things at once.
    private var heading: String {
        offerHeadingKind(for: model.offer.phase) == .question ? copy.offerAsk : copy.offerHeading
    }

    /// A send that is held or in flight is not closed away: its Cancel or its result stays in view.
    private var closable: Bool {
        switch model.offer.phase {
        case .holding, .sending: return false
        default: return true
        }
    }

    private func titleAndSummary(_ offer: SendOffer) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(offer.title).font(.system(size: 13, weight: .semibold)).foregroundStyle(ink).lineLimit(1).truncationMode(.tail)
            if !offer.summary.isEmpty {
                Text(offer.summary).font(.system(size: 12)).foregroundStyle(dim).lineLimit(2)
                    .fixedSize(horizontal: false, vertical: true)
            }
        }
        .accessibilityElement(children: .combine)
    }

    /// Slack and email, exactly as they will be sent. A few addresses: first two, a count and a way
    /// to see every one. When someone outside the person's own domain is among them, every address
    /// is listed before the click, and the list scrolls inside a fixed height so the buttons stay put.
    private func destinations(_ offer: SendOffer) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            if let slack = offer.slack {
                line("bubble.left.fill", slack.me ? copy.offerSlackDM : "Slack #\(slack.name)")
            }
            if !offer.emails.isEmpty {
                let first = Array(offer.emails.prefix(2))
                let more = offer.emails.count - first.count
                let listAll = offer.showAll == true || model.offerShowAll
                HStack(alignment: listAll ? .top : .firstTextBaseline, spacing: 6) {
                    Image(systemName: "envelope").font(.system(size: 10, weight: .medium)).foregroundStyle(dim).frame(width: 14, height: listAll ? 17 : nil)
                        .accessibilityHidden(true)
                    if listAll {
                        ScrollView(.vertical, showsIndicators: offer.emails.count > 5) {
                            VStack(alignment: .leading, spacing: 2) {
                                ForEach(offer.emails, id: \.self) { address in
                                    Text(address == offer.me ? "\(address) (\(copy.offerMe))" : address)
                                        .font(.system(size: 12)).foregroundStyle(ink).lineLimit(1).truncationMode(.middle)
                                        .frame(maxWidth: .infinity, minHeight: 17, maxHeight: 17, alignment: .leading)
                                }
                            }
                        }
                        // Seven whole rows, then it scrolls: the buttons below never move.
                        .frame(maxHeight: 7 * 17 + 6 * 2)
                    } else {
                        Text(first.joined(separator: ", ") + (more > 0 ? copy.offerAndMore(more) : ""))
                            .font(.system(size: 12)).foregroundStyle(ink).lineLimit(1).truncationMode(.middle)
                    }
                    Spacer(minLength: 4)
                    if listAll, offer.emails.count > 7 {
                        // The list scrolls: say so, so the rows below the fold are not a hidden "+N".
                        Text(copy.offerScrollAll(offer.emails.count)).font(.system(size: 11)).foregroundStyle(dim)
                            .multilineTextAlignment(.trailing).frame(width: 96, alignment: .trailing)
                    }
                    if offer.showAll != true, offer.emails.count > first.count {
                        Button { agent?.toggleAll() } label: {
                            Text(copy.offerAllRecipients(model.offerShowAll)).font(.system(size: 11, weight: .medium)).foregroundStyle(emberText)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(copy.offerAllRecipients(model.offerShowAll))
                    }
                }
                .accessibilityElement(children: .contain)
            }
        }
    }

    private func line(_ symbol: String, _ text: String) -> some View {
        HStack(spacing: 6) {
            Image(systemName: symbol).font(.system(size: 10, weight: .medium)).foregroundStyle(dim).frame(width: 14)
                .accessibilityHidden(true)
            Text(text).font(.system(size: 12)).foregroundStyle(ink).lineLimit(1).truncationMode(.tail)
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }

    private func sendLabel(_ offer: SendOffer) -> String {
        switch (offer.slack, offer.emails.isEmpty) {
        case (.some, false): return copy.offerSendAll
        case (.some(let slack), true): return copy.offerSendSlack(slack)
        default: return copy.offerSendMail(count: offer.emails.count, onlyMe: offer.emails.count == 1 && offer.emails.first == offer.me)
        }
    }

    private func primary(_ label: String, id: String, enabled: Bool = true, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(label).font(.system(size: 12, weight: .semibold)).foregroundStyle(onEmber)
                .lineLimit(1).padding(.horizontal, 14).frame(height: 28)
                .background(Capsule().fill(ember))
        }
        .buttonStyle(PressStyle())
        .disabled(!enabled)
        .accessibilityLabel(label)
        .accessibilityIdentifier(id)
    }

    private func secondary(_ label: String, id: String, action: @escaping () -> Void) -> some View {
        Pill(ink: ink, active: false, label: label, action: action) {
            Text(label).font(.system(size: 12, weight: .semibold)).lineLimit(1)
        }
        .accessibilityIdentifier(id)
    }

    // MARK: States

    @ViewBuilder private func offering(_ offer: SendOffer, note: String?) -> some View {
        titleAndSummary(offer)
        if let note {
            Text(note).font(.system(size: 11, weight: .medium)).foregroundStyle(emberText).fixedSize(horizontal: false, vertical: true)
        }
        switch offer.mode {
        case "send" where offer.canSend:
            destinations(offer)
            if let n = offer.leftOut, n > 0 {
                Text(copy.offerShortened(n)).font(.system(size: 11)).foregroundStyle(dim).fixedSize(horizontal: false, vertical: true)
            }
            if let choices = offer.choices { slackChoice(choices, hint: false) }
            HStack(spacing: 8) {
                primary(sendLabel(offer), id: "offer.send") { agent?.send() }
                secondary(copy.offerEdit, id: "offer.edit") { agent?.openCard() }
                Spacer(minLength: 0)
            }
        case "card":
            Text(cardWhy(offer)).font(.system(size: 12)).foregroundStyle(dim).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                primary(copy.offerEdit, id: "offer.edit") { agent?.openCard() }
                Spacer(minLength: 0)
            }
        case "connect":
            Text(copy.offerConnect).font(.system(size: 12)).foregroundStyle(dim).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                primary(copy.offerConnectButton, id: "offer.connect") { agent?.openCard() }
                Spacer(minLength: 0)
            }
        default:
            Text(copy.offerChoose).font(.system(size: 12)).foregroundStyle(dim)
            if let choices = offer.choices { slackChoice(choices, hint: true) }
            HStack(spacing: 8) {
                primary(copy.offerChooseCard, id: "offer.open") { agent?.openCard() }
                Spacer(minLength: 0)
            }
        }
    }

    private func cardWhy(_ offer: SendOffer) -> String {
        switch offer.why {
        case "many": return copy.offerCardMany(offer.emails.count)
        case "suggested": return copy.offerCardSuggested
        default: return copy.offerCardLong
        }
    }

    /// The one-time pick of a default Slack channel. It saves the choice and shows what is now
    /// certain; it never sends.
    private func slackChoice(_ choices: SendOffer.Choices, hint: Bool) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            if hint { Text(copy.offerChooseSlack).font(.system(size: 11)).foregroundStyle(dim).fixedSize(horizontal: false, vertical: true) }
            else { Text(copy.offerPickSlack).font(.system(size: 11)).foregroundStyle(dim) }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 6) {
                    if let me = choices.me {
                        chip(copy.offerSlackDM, id: "offer.slack.\(me)") { agent?.chooseSlack(me) }
                    }
                    ForEach(choices.channels.prefix(6), id: \.id) { channel in
                        chip("#\(channel.name)", id: "offer.slack.\(channel.id)") { agent?.chooseSlack(channel.id) }
                    }
                }
            }
        }
    }

    private func chip(_ label: String, id: String, action: @escaping () -> Void) -> some View {
        Pill(ink: ink, active: false, label: label, action: action) {
            Text(label).font(.system(size: 11, weight: .semibold)).lineLimit(1)
        }
        .accessibilityIdentifier(id)
    }

    private func holding(_ offer: SendOffer?, retry: Bool, until: Date) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            if let offer {
                titleAndSummary(offer)
                destinations(offer)
            }
            // A bar that fills over the five seconds and the seconds left in words. With reduced
            // motion the bar steps once a second instead of gliding.
            TimelineView(.periodic(from: .now, by: reduceMotion ? 1 : 0.1)) { context in
                let left = max(0, until.timeIntervalSince(context.date))
                VStack(alignment: .leading, spacing: 6) {
                    Text(copy.offerHolding(Int(left.rounded(.up)))).font(.system(size: 12, weight: .semibold)).foregroundStyle(ink)
                    GeometryReader { geo in
                        ZStack(alignment: .leading) {
                            Capsule().fill(ink.opacity(0.12))
                            Capsule().fill(ember).frame(width: geo.size.width * CGFloat(1 - left / OfferFlow.hold))
                        }
                    }
                    .frame(height: 3)
                    .accessibilityHidden(true)
                }
                .accessibilityElement(children: .ignore)
                .accessibilityLabel(copy.offerHolding(Int(left.rounded(.up))))
            }
            HStack(spacing: 8) {
                Pill(ink: ink, active: true, label: copy.offerHoldCancel, action: { agent?.cancel() }) {
                    Text(copy.offerHoldCancel).font(.system(size: 12, weight: .semibold))
                }
                .keyboardShortcut(.cancelAction)
                .accessibilityIdentifier("offer.cancel")
                Spacer(minLength: 0)
            }
        }
    }

    private func status(_ text: String, working: Bool) -> some View {
        HStack(spacing: 8) {
            Text(text).font(.system(size: 12, weight: .semibold)).foregroundStyle(ink)
            if working { WorkingDots(color: ink) }
            Spacer(minLength: 0)
        }
        .accessibilityElement(children: .combine)
    }

    private var lost: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(copy.offerUnknownTitle).font(.system(size: 13, weight: .semibold)).foregroundStyle(emberText)
            Text(copy.offerUnknownHelp).font(.system(size: 12)).foregroundStyle(dim).fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                primary(copy.offerOpenMeeting, id: "offer.open") { agent?.openCard() }
                Spacer(minLength: 0)
            }
        }
    }

    @ViewBuilder private func done(_ reply: SendReply) -> some View {
        let deliveries = reply.deliveries ?? []
        let failed = deliveries.contains { $0.state == "failed" }
        let unknown = deliveries.contains { $0.state == "unknown" }
        switch reply.outcome {
        case "sent":
            Text(copy.offerSentTitle).font(.system(size: 13, weight: .semibold)).foregroundStyle(ink)
        case "card":
            Text(copy.offerCardTitle).font(.system(size: 13, weight: .semibold)).foregroundStyle(emberText)
        case "refused":
            Text(copy.offerRefusedTitle).font(.system(size: 13, weight: .semibold)).foregroundStyle(emberText)
        case "sending": status(copy.offerSending, working: true)
        default:
            Text(agent?.title(for: reply) ?? "").font(.system(size: 13, weight: .semibold)).foregroundStyle(emberText)
        }
        if !deliveries.isEmpty {
            VStack(alignment: .leading, spacing: 5) {
                ForEach(Array(deliveries.enumerated()), id: \.offset) { _, d in
                    deliveryLine(d)
                }
            }
        }
        if reply.outcome == "unknown" || unknown {
            Text(copy.offerUnknownHelp).font(.system(size: 12)).foregroundStyle(dim).fixedSize(horizontal: false, vertical: true)
        }
        if reply.outcome != "sent" {
            HStack(spacing: 8) {
                // Only what failed before anything left can be sent again from here.
                if failed, !unknown {
                    primary(reply.outcome == "partial" ? copy.offerRetry : copy.offerRetryAll, id: "offer.retry") { agent?.retry() }
                    secondary(copy.offerOpenMeeting, id: "offer.open") { agent?.openCard() }
                } else {
                    primary(copy.offerOpenMeeting, id: "offer.open") { agent?.openCard() }
                }
                Spacer(minLength: 0)
            }
        }
    }

    private func deliveryLine(_ d: SendReply.Delivery) -> some View {
        let symbol: String, color: Color, word: String
        switch d.state {
        case "sent": (symbol, color, word) = ("checkmark.circle.fill", ink.opacity(0.85), "")
        case "failed": (symbol, color, word) = ("xmark.circle.fill", emberText, copy.offerLineFailed)
        case "unknown": (symbol, color, word) = ("questionmark.circle.fill", emberText, copy.offerLineUnknown)
        default: (symbol, color, word) = ("circle.dotted", dim, copy.offerLineSending)
        }
        let name = d.kind == "slack" ? (d.me ? copy.offerSlackDM : "Slack #\(d.label)") : d.label
        return HStack(spacing: 6) {
            Image(systemName: symbol).font(.system(size: 11, weight: .semibold)).foregroundStyle(color).frame(width: 14)
                .accessibilityHidden(true)
            Text(name).font(.system(size: 12)).foregroundStyle(ink).lineLimit(1).truncationMode(.middle)
            Spacer(minLength: 4)
            if !word.isEmpty { Text(word).font(.system(size: 11, weight: .medium)).foregroundStyle(color).lineLimit(1) }
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([name, word.isEmpty ? copy.offerSentTitle : word].joined(separator: ", "))
    }
}
