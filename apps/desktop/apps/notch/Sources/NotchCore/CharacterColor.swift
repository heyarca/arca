import Foundation

// The saved character color, applied to the body art the way the app does it
// (apps/desktop/src/design/characterColor.ts `characterTables`): a gradient map over the body's own
// luminance, so the matte shading survives. Keep the constants and math identical to the TS file.

public struct ToneTables: Equatable, Sendable {
    public var r: [Double]
    public var g: [Double]
    public var b: [Double]
}

/// Median Rec. 709 luminance (sRGB values) of the opaque pixels of arca-character-body.png.
private let bodyMid = 0.4264
private let stops = 16

public func parseHex(_ hex: String) -> (r: Double, g: Double, b: Double)? {
    guard hex.count == 7, hex.hasPrefix("#"), let n = UInt32(hex.dropFirst(), radix: 16) else { return nil }
    return (Double((n >> 16) & 255) / 255, Double((n >> 8) & 255) / 255, Double(n & 255) / 255)
}

private func hsl(_ r: Double, _ g: Double, _ b: Double) -> (h: Double, s: Double, l: Double) {
    let hi = max(r, g, b), lo = min(r, g, b)
    let l = (hi + lo) / 2
    if hi == lo { return (0, 0, l) }
    let d = hi - lo
    let s = l > 0.5 ? d / (2 - hi - lo) : d / (hi + lo)
    let h = hi == r ? (g - b) / d + (g < b ? 6 : 0) : hi == g ? (b - r) / d + 2 : (r - g) / d + 4
    return (h / 6, s, l)
}

private func rgb(_ h: Double, _ s: Double, _ l: Double) -> (Double, Double, Double) {
    if s == 0 { return (l, l, l) }
    let q = l < 0.5 ? l * (1 + s) : l + s - l * s
    let p = 2 * l - q
    func channel(_ t: Double) -> Double {
        let u = t < 0 ? t + 1 : t > 1 ? t - 1 : t
        if u < 1.0 / 6 { return p + (q - p) * 6 * u }
        if u < 1.0 / 2 { return q }
        if u < 2.0 / 3 { return p + (q - p) * (2.0 / 3 - u) * 6 }
        return p
    }
    return (channel(h + 1.0 / 3), channel(h), channel(h - 1.0 / 3))
}

/// Per-channel output for 16 evenly spaced body-luminance inputs; nil for a color that is not #rrggbb.
public func characterTables(_ hex: String) -> ToneTables? {
    guard let c = parseHex(hex) else { return nil }
    let (h, s, l) = hsl(c.r, c.g, c.b)
    let base = min(max(l, 0.16), 0.74)
    let sat = s * (l > 0.74 ? 0.55 : 1)
    var out = ToneTables(r: [], g: [], b: [])
    for i in 0..<stops {
        let offset = Double(i) / Double(stops - 1) - bodyMid
        let light = min(max(base + offset * 1.25, 0.03), 0.97)
        let shadowSat = min(1, sat * (1 - max(0, -offset)))
        let (r, g, b) = rgb(h, shadowSat, light)
        out.r.append(r); out.g.append(g); out.b.append(b)
    }
    return out
}

/// SVG feFuncType="table": linear interpolation between evenly spaced values over 0…1.
public func lookup(_ table: [Double], _ x: Double) -> Double {
    let pos = min(max(x, 0), 1) * Double(table.count - 1)
    let i = min(Int(pos), table.count - 2)
    return table[i] + (table[i + 1] - table[i]) * (pos - Double(i))
}

/// Tints one opaque pixel (sRGB 0…1): luminance in, gradient-map color out.
public func tint(_ r: Double, _ g: Double, _ b: Double, with tables: ToneTables) -> (Double, Double, Double) {
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b
    return (lookup(tables.r, y), lookup(tables.g, y), lookup(tables.b, y))
}
