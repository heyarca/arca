import Foundation
import IOKit.ps
import Network

@main
struct RecordingResources {
    static func main() {
        if CommandLine.arguments.dropFirst().first == "network" {
            let monitor = NWPathMonitor()
            monitor.pathUpdateHandler = { path in
                // Unknown and offline paths are not suitable for prefetch.
                exit(path.status == .satisfied && !path.isExpensive && !path.isConstrained ? 0 : 1)
            }
            monitor.start(queue: DispatchQueue(label: "Recording download network"))
            dispatchMain()
        }
        let process = ProcessInfo.processInfo
        guard !process.isLowPowerModeEnabled, process.thermalState == .nominal,
              let info = IOPSCopyPowerSourcesInfo()?.takeRetainedValue(),
              let sources = IOPSCopyPowerSourcesList(info)?.takeRetainedValue() as? [CFTypeRef] else { exit(1) }
        for source in sources {
            guard let description = IOPSGetPowerSourceDescription(info, source)?.takeUnretainedValue() as? [String: Any],
                  description[kIOPSTypeKey] as? String == kIOPSInternalBatteryType,
                  description[kIOPSPowerSourceStateKey] as? String == kIOPSBatteryPowerValue else { continue }
            guard let current = description[kIOPSCurrentCapacityKey] as? Int,
                  let max = description[kIOPSMaxCapacityKey] as? Int, max > 0,
                  current * 5 >= max else { exit(1) }
        }
    }
}
