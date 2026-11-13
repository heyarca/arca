#if os(macOS)
import SwiftUI

struct MacMemoryPane: View {
    @Binding var search: String

    var body: some View {
        VStack(spacing: 12) {
            TextField(L("기억 검색", "Search memories"), text: $search)
                .textFieldStyle(.plain)
                .font(.system(.callout))
                .padding(.horizontal, 14)
                .padding(.vertical, 10)
                .background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 12))
                .padding(.horizontal, 20)
                .padding(.top, 18)
            BrainView(searchQuery: search)
        }
    }
}
#endif
