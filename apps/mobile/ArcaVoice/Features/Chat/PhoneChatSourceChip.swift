#if os(iOS)
import ArcaVoiceKit
import SwiftUI

struct PhoneChatSourceChip: View {
    let onIPhone: Bool

    var body: some View {
        Text(onIPhone ? L("이 iPhone", "This iPhone") : L("맥", "Mac"))
            .font(.caption2.weight(.medium))
            .foregroundStyle(ArcaTheme.mute)
            .lineLimit(1)
            .padding(.horizontal, 7)
            .padding(.vertical, 4)
            .background(ArcaTheme.surface, in: Capsule())
    }
}
#endif
