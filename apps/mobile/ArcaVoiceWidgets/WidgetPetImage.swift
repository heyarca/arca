import SwiftUI

/// The companion art from this extension's own asset catalog. ActivityKit draws
/// a gray square when a widget image is large, so WidgetPet stays a 48pt
/// @1x/@2x/@3x raster; `scripts/check-widget-assets.py` fails the build otherwise.
struct WidgetPetImage: View {
    var body: some View {
        Image("WidgetPet")
            .renderingMode(.original)
            .resizable()
    }
}
