import AppKit
import SwiftUI

/// Loads a bundled provider SVG as a template image so it can be tinted with
/// the provider accent. Returns `nil` when the resource is missing or unreadable,
/// letting the caller render its fallback instead of an empty slot.
enum ProviderIconLoader {
    private static let cache = NSCache<NSString, NSImage>()

    static func image(named name: String) -> NSImage? {
        let key = name as NSString
        if let cached = cache.object(forKey: key) {
            return cached
        }
        guard
            let url = Bundle.module.url(
                forResource: name,
                withExtension: "svg",
                subdirectory: "Icons"
            ),
            let image = NSImage(contentsOf: url)
        else {
            return nil
        }
        // The upstream SVGs declare `1em` dimensions, which NSImage resolves to a
        // 1x1 logical size. Restore the intended 24pt artwork box; the vector
        // representation still scales cleanly to the requested frame.
        image.size = NSSize(width: 24, height: 24)
        image.isTemplate = true
        cache.setObject(image, forKey: key)
        return image
    }
}

/// Renderer for the provider glyphs from gokuscraper/ai-icons (MIT License).
/// Unknown providers keep the accent dot used by the web dashboard.
struct ProviderIconView: View {
    let provider: String
    let color: Color
    var size: CGFloat = 14

    var body: some View {
        if let name = ProviderCatalog.icon(for: provider),
           let image = ProviderIconLoader.image(named: name) {
            Image(nsImage: image)
                .resizable()
                .renderingMode(.template)
                .scaledToFit()
                .frame(width: size, height: size)
                .foregroundStyle(color)
                .accessibilityLabel(ProviderCatalog.title(for: provider))
        } else {
            Circle()
                .fill(color)
                .frame(width: max(size * 0.5, 6), height: max(size * 0.5, 6))
                .accessibilityHidden(true)
        }
    }
}
