// Renders the LLM Stats app icon master (1024x1024 PNG).
//
// Design: macOS-style rounded square with an indigo→cyan gradient, four
// ascending white quota bars and a small AI "spark" above the tallest bar.
//
// Usage: swift scripts/render-icon.swift <output.png>
// Then build AppIcon.icns with scripts/make-icon.sh.

import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let size = 1024
let colorSpace = CGColorSpace(name: CGColorSpace.sRGB)!
guard let ctx = CGContext(
    data: nil,
    width: size,
    height: size,
    bitsPerComponent: 8,
    bytesPerRow: 0,
    space: colorSpace,
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
) else {
    fatalError("could not create bitmap context")
}

ctx.clear(CGRect(x: 0, y: 0, width: size, height: size))

// Rounded square (Big Sur grid: ~824pt shape inside the 1024pt canvas).
let shape = CGRect(x: 100, y: 100, width: 824, height: 824)
let shapePath = CGPath(roundedRect: shape, cornerWidth: 185, cornerHeight: 185, transform: nil)

ctx.saveGState()
ctx.addPath(shapePath)
ctx.clip()
let gradientColors = [
    CGColor(red: 0.31, green: 0.27, blue: 0.90, alpha: 1.0), // indigo
    CGColor(red: 0.02, green: 0.71, blue: 0.83, alpha: 1.0), // cyan
] as CFArray
let gradient = CGGradient(colorsSpace: colorSpace, colors: gradientColors, locations: [0, 1])!
ctx.drawLinearGradient(
    gradient,
    start: CGPoint(x: 100, y: 924),
    end: CGPoint(x: 924, y: 100),
    options: []
)
ctx.restoreGState()

// Ascending quota bars.
ctx.setFillColor(CGColor(red: 1, green: 1, blue: 1, alpha: 0.96))
let barWidth: CGFloat = 80
let gap: CGFloat = 44
let startX: CGFloat = 286
let baseline: CGFloat = 280
let heights: [CGFloat] = [180, 260, 350, 440]
for (index, height) in heights.enumerated() {
    let x = startX + CGFloat(index) * (barWidth + gap)
    let bar = CGRect(x: x, y: baseline, width: barWidth, height: height)
    ctx.addPath(CGPath(roundedRect: bar, cornerWidth: 36, cornerHeight: 36, transform: nil))
    ctx.fillPath()
}

// Four-point spark above the tallest bar.
func sparkPath(center: CGPoint, radius: CGFloat) -> CGPath {
    let path = CGMutablePath()
    let inner = radius * 0.28
    path.move(to: CGPoint(x: center.x, y: center.y + radius))
    path.addQuadCurve(
        to: CGPoint(x: center.x + radius, y: center.y),
        control: CGPoint(x: center.x + inner, y: center.y + inner)
    )
    path.addQuadCurve(
        to: CGPoint(x: center.x, y: center.y - radius),
        control: CGPoint(x: center.x + inner, y: center.y - inner)
    )
    path.addQuadCurve(
        to: CGPoint(x: center.x - radius, y: center.y),
        control: CGPoint(x: center.x - inner, y: center.y - inner)
    )
    path.addQuadCurve(
        to: CGPoint(x: center.x, y: center.y + radius),
        control: CGPoint(x: center.x - inner, y: center.y + inner)
    )
    path.closeSubpath()
    return path
}
ctx.addPath(sparkPath(center: CGPoint(x: 698, y: 800), radius: 60))
ctx.fillPath()

guard let image = ctx.makeImage() else { fatalError("could not render image") }
let output = URL(fileURLWithPath: CommandLine.arguments[1]) as CFURL
guard let destination = CGImageDestinationCreateWithURL(
    output, UTType.png.identifier as CFString, 1, nil
) else {
    fatalError("could not create PNG destination")
}
CGImageDestinationAddImage(destination, image, nil)
guard CGImageDestinationFinalize(destination) else { fatalError("PNG write failed") }
print("rendered \(CommandLine.arguments[1])")