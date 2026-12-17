import CoreGraphics
import CoreText
import Foundation
import ImageIO
import Vision

struct OcrBlock: Encodable {
    let text: String
    let x: Float
    let y: Float
    let width: Float
    let height: Float
    let confidence: Float
}

struct VisionOcrResult: Encodable {
    let ok: Bool
    let text: String
    let blocks: [OcrBlock]
    let elapsedMs: UInt64
    let backend: String
}

/// Runs Apple native `VNRecognizeTextRequest` with zero extra downloaded model files.
/// Converts Vision bottom-left bounding boxes into normalized top-left `[0, 1]` coordinates
/// and sorts blocks in natural reading order (top-to-bottom rows, left-to-right columns).
func recognizeCGImage(_ cgImage: CGImage, fast: Bool = false) throws -> VisionOcrResult {
    let started = DispatchTime.now().uptimeNanoseconds
    var collected: [OcrBlock] = []
    var reqError: Error?

    let request = VNRecognizeTextRequest { req, err in
        if let err = err {
            reqError = err
            return
        }
        guard let observations = req.results as? [VNRecognizedTextObservation] else {
            return
        }
        for obs in observations {
            guard let top = obs.topCandidates(1).first else { continue }
            let trimmed = top.string.trimmingCharacters(in: .whitespacesAndNewlines)
            if trimmed.isEmpty { continue }

            // Vision origin is bottom-left; convert to top-left [0, 1]
            let box = obs.boundingBox
            let x = Float(max(0.0, min(1.0, box.origin.x)))
            let h = Float(max(0.0, min(1.0, box.size.height)))
            let y = Float(max(0.0, min(1.0, 1.0 - box.origin.y - box.size.height)))
            let w = Float(max(0.0, min(1.0, box.size.width)))
            collected.append(OcrBlock(
                text: trimmed,
                x: x,
                y: y,
                width: w,
                height: h,
                confidence: top.confidence
            ))
        }
    }

    request.recognitionLevel = fast ? .fast : .accurate
    request.usesLanguageCorrection = true
    request.recognitionLanguages = ["zh-Hans", "zh-Hant", "en-US"]

    let handler = VNImageRequestHandler(cgImage: cgImage, options: [:])
    try handler.perform([request])
    if let err = reqError {
        throw err
    }

    // Sort in reading order: cluster rows whose vertical centers differ by <= 0.025
    let sorted = collected.sorted { a, b in
        let ay = a.y + a.height * 0.5
        let by = b.y + b.height * 0.5
        if abs(ay - by) > 0.025 {
            return ay < by
        }
        return a.x < b.x
    }

    let joined = sorted.map(\.text).joined(separator: "\n")
    let elapsedMs = (DispatchTime.now().uptimeNanoseconds - started) / 1_000_000
    return VisionOcrResult(
        ok: true,
        text: joined,
        blocks: sorted,
        elapsedMs: elapsedMs,
        backend: "apple-vision-native"
    )
}

func loadCGImage(at path: String) -> CGImage? {
    let url = URL(fileURLWithPath: path)
    guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
    return CGImageSourceCreateImageAtIndex(src, 0, nil)
}

/// Renders a crisp offscreen synthetic bitmap containing real CJK + English text via CoreGraphics/CoreText
/// so `--self-check` proves real Apple Vision OCR without any screen-capture popup or UI window.
func renderSelfCheckImage() -> CGImage? {
    let width = 900
    let height = 260
    let colorSpace = CGColorSpaceCreateDeviceRGB()
    let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue
    guard let ctx = CGContext(
        data: nil,
        width: width,
        height: height,
        bitsPerComponent: 8,
        bytesPerRow: width * 4,
        space: colorSpace,
        bitmapInfo: bitmapInfo
    ) else { return nil }

    // Clean light background
    ctx.setFillColor(red: 1.0, green: 1.0, blue: 1.0, alpha: 1.0)
    ctx.fill(CGRect(x: 0, y: 0, width: width, height: height))

    let font = CTFontCreateWithName("PingFangSC-Semibold" as CFString, 42.0, nil)
    let color = CGColor(red: 0.08, green: 0.10, blue: 0.14, alpha: 1.0)
    let attrs: [CFString: Any] = [
        kCTFontAttributeName: font,
        kCTForegroundColorAttributeName: color
    ]

    let lines = [
        ("Votype 架构评审纪要", 160.0),
        ("Kubernetes GraphQL Rust VisionOCR", 75.0)
    ]

    for (str, y) in lines {
        let attrStr = CFAttributedStringCreate(nil, str as CFString, attrs as CFDictionary)!
        let ctLine = CTLineCreateWithAttributedString(attrStr)
        ctx.textPosition = CGPoint(x: 40.0, y: y)
        CTLineDraw(ctLine, ctx)
    }

    return ctx.makeImage()
}

func emitJson<T: Encodable>(_ value: T) {
    let encoder = JSONEncoder()
    if let data = try? encoder.encode(value), let str = String(data: data, encoding: .utf8) {
        print(str)
        fflush(stdout)
    }
}

@main
struct VotypeVisionOcrMain {
    static func main() {
        let args = CommandLine.arguments
        var imagePath: String?
        var fast = false
        var selfCheck = false

        var i = 1
        while i < args.count {
            switch args[i] {
            case "--self-check":
                selfCheck = true
            case "--fast":
                fast = true
            case "--image":
                if i + 1 < args.count { imagePath = args[i + 1]; i += 1 }
            default:
                break
            }
            i += 1
        }

        do {
            if selfCheck || imagePath == nil {
                guard let img = renderSelfCheckImage() else {
                    fputs("failed to render offscreen self-check image\n", stderr)
                    exit(2)
                }
                let result = try recognizeCGImage(img, fast: fast)
                emitJson(result)
                let recognizedOk = result.text.contains("Votype") && result.text.contains("Kubernetes")
                exit(recognizedOk ? 0 : 3)
            }

            if let path = imagePath {
                guard let img = loadCGImage(at: path) else {
                    fputs("failed to load image at \(path)\n", stderr)
                    exit(2)
                }
                let result = try recognizeCGImage(img, fast: fast)
                emitJson(result)
                exit(0)
            }
        } catch {
            fputs("Vision OCR error: \(error.localizedDescription)\n", stderr)
            exit(1)
        }
    }
}
