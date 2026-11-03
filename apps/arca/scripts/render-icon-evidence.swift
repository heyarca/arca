import SwiftUI
import AppKit

// App glyph implementations are extracted into generated-glyphs.swift by
// verify-icon-fixes.py. Only bundle image lookup is adapted to NSImage.
struct IconEvidence: View {
    var tabs: some View {
        HStack(spacing: 30) {
            VStack {
                Image(nsImage: asset("ArcaVoice/Assets.xcassets/TabHome.imageset/TabHome-3x.png"))
                    .renderingMode(.original).resizable().scaledToFit().frame(width: 24, height: 24)
                Text("Home").foregroundStyle(.orange)
            }
            VStack {
                Image(nsImage: asset("ArcaVoice/Assets.xcassets/TabChat.imageset/TabChat.svg"))
                    .renderingMode(.template).resizable().scaledToFit().frame(width: 24, height: 24)
                Text("Chat")
            }
        }.padding(14).background(.white.opacity(0.08), in: Capsule())
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("ARCA · icon regression render").font(.title3.bold())
            Text("Native SwiftUI components on Mac — not an iPhone screenshot").font(.caption)
            HStack(alignment: .top, spacing: 40) {
                VStack(spacing: 14) {
                    Text("Before · source baseline 4ddd386").font(.caption.bold())
                    HStack(spacing: 30) {
                        Image(nsImage: asset("ArcaVoice/Assets.xcassets/TabHome.imageset/TabHome.svg"))
                            .renderingMode(.template).resizable().scaledToFit().foregroundStyle(.orange).frame(width:24,height:24)
                        Image(nsImage: asset("ArcaVoice/Assets.xcassets/TabChat.imageset/TabChat.svg"))
                            .renderingMode(.template).resizable().scaledToFit().frame(width:24,height:24)
                    }
                    HStack {
                        LegacyGlyph(pose:"code").frame(width:22,height:22)
                        Spacer().frame(width:80)
                        Image(systemName: "laptopcomputer").font(.system(size:11,weight:.bold)).foregroundStyle(.orange)
                    }.padding(8).background(.black,in:Capsule())
                    Text("compact: duplicated code symbol").font(.caption2)
                    LegacyGlyph(pose:"code").frame(width:44,height:44)
                    Text("expanded").font(.caption2)
                }.frame(width:270)
                VStack(spacing:14) {
                    Text("After · actual patched glyph body").font(.caption.bold())
                    tabs
                    HStack {
                        CompanionGlyph(pose:"code").frame(width:22,height:22)
                        Spacer().frame(width:80)
                    }.padding(8).background(.black,in:Capsule())
                    Text("compact: companion only, timer when recording").font(.caption2)
                    HStack(spacing:20) {
                        CompanionGlyph(pose:"code").frame(width:44,height:44)
                        CompanionGlyph(pose:"sleep").frame(width:18,height:18)
                    }
                    Text("expanded 44pt / minimal 18pt").font(.caption2)
                }.frame(width:300)
            }
            Text("Gray screenshot patch is not reproduced here; original PNG has transparent corners.").font(.caption2)
        }.padding(24).foregroundStyle(.white).background(Color(white:0.07)).frame(width:670,height:370)
    }
}
@MainActor func asset(_ relative: String) -> NSImage { NSImage(contentsOf: AssetImages.root.appending(path:relative))! }
@main struct RenderEvidence {
    @MainActor static func main() throws {
        AssetImages.root = URL(fileURLWithPath:CommandLine.arguments[1])
        let output = URL(fileURLWithPath:CommandLine.arguments[2])
        try FileManager.default.createDirectory(at:output,withIntermediateDirectories:true)
        func save<V:View>(_ view: V, _ name: String, scale:CGFloat=3) throws {
            let r=ImageRenderer(content:view); r.scale=scale
            guard let cg=r.cgImage else { fatalError("ImageRenderer returned nil") }
            let bitmap=NSBitmapImageRep(cgImage:cg)
            try bitmap.representation(using:.png,properties:[:])!.write(to:output.appending(path:name))
        }
        try save(IconEvidence(),"before-after-native.png",scale:2)
        try save(LegacyGlyph(pose:"code").frame(width:22,height:22).padding(10),"baseline-overflow-22-code.png")
        for size in [18,22,34,44] {
            for pose in ["idle","code","music","sleep","stretch"] {
                try save(CompanionGlyph(pose:pose == "idle" ? nil : pose).frame(width:CGFloat(size),height:CGFloat(size)).padding(10),"bounds-\(size)-\(pose).png")
            }
        }
        print("PASS native ImageRenderer: before-after-native.png and 20 transparent bound snapshots")
    }
}
