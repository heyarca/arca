#if os(iOS)
import SwiftUI

/// Arca's reaction glyph in a small orange chip under the person's message.
struct PhoneReactionChip: View {
    let reaction: PhoneReaction

    var body: some View {
        Image(systemName: reaction.symbol)
            .font(.callout.weight(.semibold))
            .foregroundStyle(ArcaTheme.ember)
            .frame(width: 36, height: 28)
            .background(ArcaTheme.ember.opacity(0.14), in: Capsule())
            .accessibilityElement()
            .accessibilityLabel(reaction.label)
    }
}
#endif
