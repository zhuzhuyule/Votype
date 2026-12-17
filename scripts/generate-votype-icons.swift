#!/usr/bin/env swift
import AppKit
import CoreGraphics
import Foundation

/// Generates the polished Apple-HIG Votype official icon suite while faithfully preserving
/// the original purple-indigo gradient + circular ring + 3 acoustic pill bars design:
/// - apps/desktop/src-tauri/icons/{icon-macos.svg,icon.png,32x32.png,128x128.png,128x128@2x.png,icon.icns,tray-template.png}
/// - apps/desktop/public/favicon.svg

let fileManager = FileManager.default
let scriptURL = URL(fileURLWithPath: CommandLine.arguments[0]).standardizedFileURL
let repoRoot = scriptURL.deletingLastPathComponent().deletingLastPathComponent()
let iconsDir = repoRoot.appendingPathComponent("apps/desktop/src-tauri/icons")
let publicDir = repoRoot.appendingPathComponent("apps/desktop/public")

try fileManager.createDirectory(at: iconsDir, withIntermediateDirectories: true)
try fileManager.createDirectory(at: publicDir, withIntermediateDirectories: true)

func makeSquirclePath(rect: CGRect, radius: CGFloat) -> CGPath {
    NSBezierPath(roundedRect: rect, xRadius: radius, yRadius: radius).cgPath
}

/// Renders the refined 1024x1024 Votype official app icon at `pixelSize x pixelSize`.
func renderVotypeIcon(pixelSize: Int) -> NSImage {
    let size = CGFloat(pixelSize)
    let scale = size / 1024.0

    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: pixelSize,
        pixelsHigh: pixelSize,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    )!
    rep.size = NSSize(width: pixelSize, height: pixelSize)

    NSGraphicsContext.saveGraphicsState()
    let nsCtx = NSGraphicsContext(bitmapImageRep: rep)!
    NSGraphicsContext.current = nsCtx
    let ctx = nsCtx.cgContext
    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)
    ctx.interpolationQuality = .high

    // Top-down 1024x1024 Apple HIG design coordinates
    ctx.translateBy(x: 0, y: size)
    ctx.scaleBy(x: scale, y: -scale)

    let cs = CGColorSpaceCreateDeviceRGB()
    let squircleRect = CGRect(x: 100, y: 100, width: 824, height: 824)
    let squircleRadius: CGFloat = 186
    let squirclePath = makeSquirclePath(rect: squircleRect, radius: squircleRadius)

    // 1. Centered soft indigo-violet ambient drop shadow (strictly zero horizontal drift)
    ctx.saveGState()
    ctx.setShadow(
        offset: CGSize(width: 0, height: -18 * scale),
        blur: 34 * scale,
        color: CGColor(colorSpace: cs, components: [0.16, 0.09, 0.44, 0.28])
    )
    ctx.addPath(squirclePath)
    ctx.setFillColor(CGColor(colorSpace: cs, components: [0.35, 0.27, 0.91, 1.0])!)
    ctx.fillPath()
    ctx.restoreGState()

    // 2. Clipped original purple-indigo surface with subtle studio glass depth
    ctx.saveGState()
    ctx.addPath(squirclePath)
    ctx.clip()

    let bgColors = [
        CGColor(colorSpace: cs, components: [0.310, 0.275, 0.898, 1.0])!, // #4F46E5
        CGColor(colorSpace: cs, components: [0.396, 0.255, 0.918, 1.0])!, // #6541EA
        CGColor(colorSpace: cs, components: [0.486, 0.227, 0.929, 1.0])!, // #7C3AED
    ] as CFArray
    let bgGrad = CGGradient(colorsSpace: cs, colors: bgColors, locations: [0.0, 0.52, 1.0])!
    ctx.drawLinearGradient(
        bgGrad,
        start: CGPoint(x: 120, y: 100),
        end: CGPoint(x: 904, y: 924),
        options: [.drawsBeforeStartLocation, .drawsAfterEndLocation]
    )

    // Soft top radial specular bloom
    let bloomColors = [
        CGColor(colorSpace: cs, components: [0.89, 0.85, 1.0, 0.24])!,
        CGColor(colorSpace: cs, components: [0.89, 0.85, 1.0, 0.0])!,
    ] as CFArray
    let bloomGrad = CGGradient(colorsSpace: cs, colors: bloomColors, locations: [0.0, 1.0])!
    ctx.drawRadialGradient(
        bloomGrad,
        startCenter: CGPoint(x: 512, y: 205),
        startRadius: 16,
        endCenter: CGPoint(x: 512, y: 260),
        endRadius: 510,
        options: []
    )

    // Subtle crisp inner glass rim
    let rimPath = makeSquirclePath(rect: squircleRect.insetBy(dx: 3.5, dy: 3.5), radius: squircleRadius - 3.5)
    ctx.addPath(rimPath)
    ctx.setStrokeColor(CGColor(colorSpace: cs, components: [1.0, 1.0, 1.0, 0.24])!)
    ctx.setLineWidth(5.5)
    ctx.strokePath()

    // 3. Official Votype Emblem: crisp ring + 3 acoustic pill bars (left medium, center tall, right short)
    ctx.saveGState()
    ctx.setShadow(
        offset: CGSize(width: 0, height: -10 * scale),
        blur: 20 * scale,
        color: CGColor(colorSpace: cs, components: [0.18, 0.06, 0.46, 0.30])
    )

    let emblemColors = [
        CGColor(colorSpace: cs, components: [1.0, 1.0, 1.0, 1.0])!,
        CGColor(colorSpace: cs, components: [0.945, 0.933, 1.0, 0.96])!,
    ] as CFArray
    let emblemGrad = CGGradient(colorsSpace: cs, colors: emblemColors, locations: [0.0, 1.0])!

    // Outer circular ring (r=278, stroke=60 -> generous 104px clearance inside 824px squircle)
    ctx.saveGState()
    let ringPath = CGMutablePath()
    ringPath.addArc(center: CGPoint(x: 512, y: 512), radius: 278, startAngle: 0, endAngle: .pi * 2, clockwise: false)
    let strokedRing = ringPath.copy(strokingWithWidth: 60, lineCap: .round, lineJoin: .round, miterLimit: 4)
    ctx.addPath(strokedRing)
    ctx.clip()
    ctx.drawLinearGradient(emblemGrad, start: CGPoint(x: 512, y: 204), end: CGPoint(x: 512, y: 820), options: [])
    ctx.restoreGState()

    // 3 symmetric acoustic pill bars (barW=62, spacing=122)
    let barW: CGFloat = 62
    let barR: CGFloat = barW / 2.0
    let bars: [(cx: CGFloat, h: CGFloat)] = [
        (390, 204), // left medium
        (512, 356), // center tall
        (634, 120), // right short
    ]
    for b in bars {
        let rect = CGRect(x: b.cx - barW / 2, y: 512 - b.h / 2, width: barW, height: b.h)
        let p = CGPath(roundedRect: rect, cornerWidth: barR, cornerHeight: barR, transform: nil)
        ctx.saveGState()
        ctx.addPath(p)
        ctx.clip()
        ctx.drawLinearGradient(emblemGrad, start: CGPoint(x: b.cx, y: rect.minY), end: CGPoint(x: b.cx, y: rect.maxY), options: [])
        ctx.restoreGState()
    }

    ctx.restoreGState() // end emblem shadow
    ctx.restoreGState() // end squircle clip

    NSGraphicsContext.restoreGraphicsState()

    let img = NSImage(size: NSSize(width: pixelSize, height: pixelSize))
    img.addRepresentation(rep)
    return img
}

/// Renders a standard Apple-HIG 44x44 (@2x) monochrome template tray icon of the Votype emblem
/// with proper 6px breathing margins on all four sides (optical diameter ~31.2px).
func renderTrayTemplate(pixelSize: Int) -> NSImage {
    let size = CGFloat(pixelSize)
    let scale = size / 44.0

    let rep = NSBitmapImageRep(
        bitmapDataPlanes: nil,
        pixelsWide: pixelSize,
        pixelsHigh: pixelSize,
        bitsPerSample: 8,
        samplesPerPixel: 4,
        hasAlpha: true,
        isPlanar: false,
        colorSpaceName: .deviceRGB,
        bytesPerRow: 0,
        bitsPerPixel: 0
    )!
    rep.size = NSSize(width: pixelSize, height: pixelSize)

    NSGraphicsContext.saveGraphicsState()
    let nsCtx = NSGraphicsContext(bitmapImageRep: rep)!
    NSGraphicsContext.current = nsCtx
    let ctx = nsCtx.cgContext
    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)

    ctx.translateBy(x: 0, y: size)
    ctx.scaleBy(x: scale, y: -scale)

    let black = CGColor(gray: 0.0, alpha: 1.0)
    ctx.setStrokeColor(black)
    ctx.setFillColor(black)

    // Outer circle (center 22,22; r=14.0, stroke=3.2 -> outer diameter 31.2px inside 44px)
    ctx.setLineWidth(3.2)
    ctx.addArc(center: CGPoint(x: 22, y: 22), radius: 14.0, startAngle: 0, endAngle: .pi * 2, clockwise: false)
    ctx.strokePath()

    // 3 crisp vertical acoustic bars inside
    let barW: CGFloat = 3.2
    let barR = barW / 2.0
    let bars: [(cx: CGFloat, h: CGFloat)] = [
        (16.0, 10.2),
        (22.0, 17.6),
        (28.0, 6.2),
    ]
    for b in bars {
        let rect = CGRect(x: b.cx - barW / 2, y: 22.0 - b.h / 2, width: barW, height: b.h)
        let p = CGPath(roundedRect: rect, cornerWidth: barR, cornerHeight: barR, transform: nil)
        ctx.addPath(p)
        ctx.fillPath()
    }

    NSGraphicsContext.restoreGraphicsState()

    let img = NSImage(size: NSSize(width: pixelSize, height: pixelSize))
    img.addRepresentation(rep)
    return img
}

func writePNG(_ image: NSImage, to url: URL) throws {
    guard let rep = image.representations.first as? NSBitmapImageRep,
          let data = rep.representation(using: .png, properties: [:]) else {
        throw NSError(domain: "VotypeIcons", code: 1, userInfo: [NSLocalizedDescriptionKey: "Failed to encode PNG"])
    }
    try data.write(to: url)
}

// 1. Generate high-res 1024x1024 master + standard Tauri PNG sizes
try writePNG(renderVotypeIcon(pixelSize: 1024), to: iconsDir.appendingPathComponent("icon.png"))
try writePNG(renderVotypeIcon(pixelSize: 256), to: iconsDir.appendingPathComponent("128x128@2x.png"))
try writePNG(renderVotypeIcon(pixelSize: 128), to: iconsDir.appendingPathComponent("128x128.png"))
try writePNG(renderVotypeIcon(pixelSize: 32), to: iconsDir.appendingPathComponent("32x32.png"))

// 2. Generate standard-margin 44x44 monochrome macOS menu bar template icon
try writePNG(renderTrayTemplate(pixelSize: 44), to: iconsDir.appendingPathComponent("tray-template.png"))

// 3. Build complete macOS .iconset -> icon.icns via iconutil
let iconsetURL = iconsDir.appendingPathComponent("Votype.iconset")
try? fileManager.removeItem(at: iconsetURL)
try fileManager.createDirectory(at: iconsetURL, withIntermediateDirectories: true)

let icnsSpecs: [(String, Int)] = [
    ("icon_16x16.png", 16),
    ("icon_16x16@2x.png", 32),
    ("icon_32x32.png", 32),
    ("icon_32x32@2x.png", 64),
    ("icon_128x128.png", 128),
    ("icon_128x128@2x.png", 256),
    ("icon_256x256.png", 256),
    ("icon_256x256@2x.png", 512),
    ("icon_512x512.png", 512),
    ("icon_512x512@2x.png", 1024),
]
for (name, px) in icnsSpecs {
    try writePNG(renderVotypeIcon(pixelSize: px), to: iconsetURL.appendingPathComponent(name))
}

let iconutil = Process()
iconutil.executableURL = URL(fileURLWithPath: "/usr/bin/iconutil")
iconutil.arguments = ["-c", "icns", iconsetURL.path, "-o", iconsDir.appendingPathComponent("icon.icns").path]
try iconutil.run()
iconutil.waitUntilExit()
if iconutil.terminationStatus != 0 {
    exit(iconutil.terminationStatus)
}
try? fileManager.removeItem(at: iconsetURL)

// 4. Write matching polished master SVG (icon-macos.svg) and crisp favicon.svg
let masterSVG = """
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1024 1024" fill="none">
  <defs>
    <linearGradient id="vt-bg" x1="120" y1="100" x2="904" y2="924" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#4F46E5"/>
      <stop offset="52%" stop-color="#6541EA"/>
      <stop offset="100%" stop-color="#7C3AED"/>
    </linearGradient>
    <radialGradient id="vt-bloom" cx="512" cy="205" r="510" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#E3D9FF" stop-opacity="0.24"/>
      <stop offset="100%" stop-color="#E3D9FF" stop-opacity="0"/>
    </radialGradient>
    <linearGradient id="vt-emblem" x1="512" y1="204" x2="512" y2="820" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#FFFFFF"/>
      <stop offset="100%" stop-color="#F1EEFF" stop-opacity="0.96"/>
    </linearGradient>
  </defs>
  <rect x="100" y="100" width="824" height="824" rx="186" fill="url(#vt-bg)"/>
  <rect x="100" y="100" width="824" height="824" rx="186" fill="url(#vt-bloom)"/>
  <rect x="103.5" y="103.5" width="817" height="817" rx="182.5" stroke="#FFFFFF" stroke-opacity="0.24" stroke-width="5.5"/>
  <circle cx="512" cy="512" r="278" stroke="url(#vt-emblem)" stroke-width="60"/>
  <rect x="359" y="410" width="62" height="204" rx="31" fill="url(#vt-emblem)"/>
  <rect x="481" y="334" width="62" height="356" rx="31" fill="url(#vt-emblem)"/>
  <rect x="603" y="452" width="62" height="120" rx="31" fill="url(#vt-emblem)"/>
</svg>
"""
try masterSVG.write(to: iconsDir.appendingPathComponent("icon-macos.svg"), atomically: true, encoding: .utf8)

let faviconSVG = """
<svg xmlns="http://www.w3.org/2000/svg" viewBox="100 100 824 824" fill="none">
  <defs>
    <linearGradient id="vt-bg" x1="120" y1="100" x2="904" y2="924" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#4F46E5"/>
      <stop offset="52%" stop-color="#6541EA"/>
      <stop offset="100%" stop-color="#7C3AED"/>
    </linearGradient>
    <radialGradient id="vt-bloom" cx="512" cy="205" r="510" gradientUnits="userSpaceOnUse">
      <stop offset="0%" stop-color="#E3D9FF" stop-opacity="0.24"/>
      <stop offset="100%" stop-color="#E3D9FF" stop-opacity="0"/>
    </radialGradient>
  </defs>
  <rect x="100" y="100" width="824" height="824" rx="186" fill="url(#vt-bg)"/>
  <rect x="100" y="100" width="824" height="824" rx="186" fill="url(#vt-bloom)"/>
  <rect x="105" y="105" width="814" height="814" rx="181" stroke="#FFFFFF" stroke-opacity="0.24" stroke-width="10"/>
  <circle cx="512" cy="512" r="278" stroke="#FFFFFF" stroke-width="64"/>
  <rect x="357" y="408" width="66" height="208" rx="33" fill="#FFFFFF"/>
  <rect x="479" y="330" width="66" height="364" rx="33" fill="#FFFFFF"/>
  <rect x="601" y="450" width="66" height="124" rx="33" fill="#FFFFFF"/>
</svg>
"""
try faviconSVG.write(to: publicDir.appendingPathComponent("favicon.svg"), atomically: true, encoding: .utf8)

print("Polished Votype official icon suite generated.")
