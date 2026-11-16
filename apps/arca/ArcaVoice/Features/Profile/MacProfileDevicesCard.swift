#if os(macOS)
import SwiftUI
import ArcaVoiceKit

struct MacProfileDevicesCard: View {
    var showsSyncDetails = false
    @State private var presence = DevicePresence.shared
    @State private var relay = RelaySync.shared

    private var devices: [DeviceHeartbeat] {
        presence.devices.contains(where: \.isSelf) ? presence.devices : [DevicePresence.selfHeartbeat()] + presence.devices
    }

    var body: some View {
        MacProfileDevicesContent(devices: devices, error: relay.lastError) {
            if showsSyncDetails {
                if presence.peers.isEmpty {
                    Text(L("아이폰에서 ARCA를 열면 여기에 함께 보여요", "Open ARCA on your iPhone and it shows up here"))
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                }
                if let peer = presence.activePeer, let activity = peer.activityLine() {
                    Text(L("\(peer.displayName)에서 \(activity)", "\(activity) on your \(peer.displayName)"))
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.dim)
                }
                if relay.lastError == nil, let at = relay.lastSyncAt {
                    Text(L("\(DevicePresenceBar.relativeLabel(at)) 동기화했어요", "Synced \(DevicePresenceBar.relativeLabel(at))"))
                        .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.mute)
                }
            }
        }
    }
}

private struct MacProfileDevicesContent<Details: View>: View {
    var devices: [DeviceHeartbeat]
    var error: String?
    @ViewBuilder var details: () -> Details

    private func tooltip(for device: DeviceHeartbeat) -> String {
        if device.isSelf {
            return L("지금 쓰고 있는 기기 · ARCA \(device.appVersion)",
                     "The device you're using · ARCA \(device.appVersion)")
        }
        let ago = DevicePresenceBar.relativeLabel(device.lastSeenAt)
        return L("\(device.displayName) · \(ago) 접속 · ARCA \(device.appVersion)",
                 "\(device.displayName) · seen \(ago) · ARCA \(device.appVersion)")
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Label {
                Text(L("기기", "Devices"))
            } icon: {
                Image(systemName: "display")
                    .symbolRenderingMode(.palette)
                    .foregroundStyle(ArcaTheme.mute, .clear)
            }
                .arcaTypography(size: 15, lineHeight: 20, weight: .medium, tracking: -0.15)
                .foregroundStyle(ArcaTheme.mute)
            VStack(spacing: 0) {
                ForEach(devices) { device in
                    HStack(spacing: 8) {
                        Circle().fill(device.isSelf || device.isRecent() ? ArcaTheme.live : ArcaTheme.mute)
                            .frame(width: 6, height: 6)
                        Text(device.isSelf ? L("이 \(device.displayName)", "This \(device.displayName)") : device.displayName)
                            .arcaTypography(size: 15, lineHeight: 20, tracking: -0.15).lineLimit(1)
                        Spacer(minLength: 0)
                        Text(device.activityLine() ?? (device.isSelf ? L("사용 중", "Active") : DevicePresenceBar.relativeLabel(device.lastSeenAt, unitsStyle: .short)))
                            .arcaTypography(size: 13, lineHeight: 16).foregroundStyle(ArcaTheme.mute).lineLimit(1)
                    }.frame(height: 32)
                        .help(tooltip(for: device))
                }
            }.padding(.horizontal, 14).padding(.vertical, 4)
                .background(ArcaTheme.surface2, in: RoundedRectangle(cornerRadius: 20))
                .overlay(RoundedRectangle(cornerRadius: 20).strokeBorder(ArcaTheme.ink.opacity(0.05)))
            if let error {
                Label(L("기기끼리 동기화하지 못하고 있어요. 네트워크를 확인해 주세요. (\(error))",
                        "Devices aren't syncing. Check your network. (\(error))"), systemImage: "exclamationmark.triangle")
                    .arcaTypography(size: 13, lineHeight: 18).foregroundStyle(ArcaTheme.o1)
            }
            details()
        }.padding(.horizontal, 16).padding(.top, 20).padding(.bottom, 16)
            .frame(maxWidth: 342).background(ArcaTheme.surface, in: RoundedRectangle(cornerRadius: 26))
            .foregroundStyle(ArcaTheme.ink)
    }
}

#if DEBUG
extension MacProfileDevicesCard {
    static func fixture() -> some View {
        MacProfileDevicesContent(devices: [
            DevicePresence.selfHeartbeat(),
            DeviceHeartbeat(device: "iphone", lastSeenAt: .now.addingTimeInterval(-120),
                            appVersion: "Fictional", systemVersion: "Fictional")
        ], error: nil) { EmptyView() }
    }
}
#endif
#endif
