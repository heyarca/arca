# Local Swift artwork

Copied unchanged from `apps/arca/ArcaVoice/Assets.xcassets` at `b1e13eaa`
(the Swift snapshot this port targets):

- `MacDayChart.svg`: `MacDayChart.imageset/MacDayChart.svg`
- `MacDayScreens.svg`: `MacDayScreens.imageset/MacDayScreens.svg`
- `MacDayClock.svg`: `MacDayClock.imageset/MacDayClock.svg`
- `MacDaySunrise.svg`: `MacDaySunrise.imageset/MacDaySunrise.svg`

`MacSidebarMemory.svg` is imported from the shared `src/assets/swift/`
folder, which already carries the same asset. The files keep their Swift
`stroke="#101113"` markup; `swift-local.css` renders them as templates with
`stroke: currentColor`, the way SwiftUI's `.renderingMode(.template)` does.

The SF Symbols used by the Condition screen have no SVG source in the Swift
repo, so `symbols.tsx` redraws simplified equivalents at the same size and
weight. They are approximations, not Apple artwork.
