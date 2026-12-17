import AVFoundation
import Foundation
import Speech

/// Unified streaming delta matching `votype_core::protocol::TranscriptDelta`.
struct TranscriptDeltaEvent: Encodable {
    let kind: String
    let committed: String
    let tentative: String
    let isFinal: Bool
    let revision: UInt64
    let locale: String?
    let onDevice: Bool?
    let message: String?
}

/// Solves non-full-snapshot stitching from `SFSpeechRecognizer` rolling recognition resets
/// and volatile segment rewrites using longest suffix/prefix overlap deduplication.
final class TranscriptStitcher {
    private var committedPrefix: String = ""
    private var lastSnapshot: String = ""
    private var revision: UInt64 = 0

    /// Accepts a partial or final transcription update from Apple Speech and returns
    /// a monotonic `(committed, tentative)` pair without losing prior clauses on window reset.
    func ingest(snapshot raw: String, isFinal: Bool) -> (committed: String, tentative: String, revision: UInt64) {
        let text = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        revision += 1

        if text.isEmpty {
            if isFinal && !lastSnapshot.isEmpty {
                committedPrefix = Self.stitchWithOverlap(committedPrefix, lastSnapshot)
                lastSnapshot = ""
            }
            return (committedPrefix, lastSnapshot, revision)
        }

        // Detect rolling reset: new non-final snapshot shrank sharply and no longer shares
        // prefix with `lastSnapshot` -> commit previous stable segment first!
        if !lastSnapshot.isEmpty && !Self.isContinuation(previous: lastSnapshot, next: text) {
            committedPrefix = Self.stitchWithOverlap(committedPrefix, lastSnapshot)
        }

        if isFinal {
            committedPrefix = Self.stitchWithOverlap(committedPrefix, text)
            lastSnapshot = ""
            return (committedPrefix, "", revision)
        } else {
            lastSnapshot = text
            let dedupedTail = Self.stripOverlapPrefix(base: committedPrefix, addition: text)
            return (committedPrefix, dedupedTail, revision)
        }
    }

    func fullText() -> String {
        if lastSnapshot.isEmpty { return committedPrefix }
        return Self.stitchWithOverlap(committedPrefix, lastSnapshot)
    }

    /// Returns true if `next` extends or mildly revises `previous` rather than resetting.
    static func isContinuation(previous: String, next: String) -> Bool {
        if next.hasPrefix(previous) || previous.hasPrefix(next) {
            return true
        }
        let prevChars = Array(previous)
        let nextChars = Array(next)
        var common = 0
        let limit = min(prevChars.count, nextChars.count)
        while common < limit && prevChars[common] == nextChars[common] {
            common += 1
        }
        // If at least 40% of the shorter string still matches at start, treat as revision
        return common > 0 && Double(common) >= Double(min(prevChars.count, nextChars.count)) * 0.4
    }

    /// Removes the longest suffix of `base` that matches a prefix of `addition`.
    static func stripOverlapPrefix(base: String, addition: String) -> String {
        if base.isEmpty { return addition }
        if addition.isEmpty { return "" }
        let baseChars = Array(base)
        let addChars = Array(addition)
        let maxOverlap = min(baseChars.count, addChars.count)
        var best = 0
        for len in stride(from: maxOverlap, through: 1, by: -1) {
            let baseSuffix = baseChars[(baseChars.count - len)..<baseChars.count]
            let addPrefix = addChars[0..<len]
            if Array(baseSuffix) == Array(addPrefix) {
                best = len
                break
            }
        }
        return String(addChars[best..<addChars.count])
    }

    static func stitchWithOverlap(_ base: String, _ addition: String) -> String {
        let trimmedBase = base.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedAdd = addition.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmedBase.isEmpty { return trimmedAdd }
        if trimmedAdd.isEmpty { return trimmedBase }
        let tail = stripOverlapPrefix(base: trimmedBase, addition: trimmedAdd)
        if tail.isEmpty { return trimmedBase }

        let needsSpace = (trimmedBase.last?.isASCII == true && trimmedBase.last?.isLetter == true)
            && (tail.first?.isASCII == true && tail.first?.isLetter == true)
        return needsSpace ? "\(trimmedBase) \(tail)" : "\(trimmedBase)\(tail)"
    }
}

func emitJson<T: Encodable>(_ value: T) {
    let encoder = JSONEncoder()
    if let data = try? encoder.encode(value), let str = String(data: data, encoding: .utf8) {
        print(str)
        fflush(stdout)
    }
}

struct SelfCheckReport: Encodable {
    let ok: Bool
    let helper: String
    let bundleIdentifier: String
    let usageDescriptionPresent: Bool
    let locale: String
    let recognizerAvailable: Bool
    let supportsOnDevice: Bool
    let stitcherVerified: Bool
}

func runStitchSelfTest() -> Bool {
    let s = TranscriptStitcher()
    _ = s.ingest(snapshot: "今天下午三点", isFinal: false)
    _ = s.ingest(snapshot: "今天下午三点开会", isFinal: false)
    // Simulate SFSpeechRecognizer rolling window reset with overlapping clause "开会"
    let r3 = s.ingest(snapshot: "开会讨论架构方案", isFinal: false)
    guard r3.committed == "今天下午三点开会" else { return false }
    guard r3.tentative == "讨论架构方案" else { return false }
    let r4 = s.ingest(snapshot: "开会讨论架构方案和延迟优化", isFinal: true)
    guard r4.committed == "今天下午三点开会讨论架构方案和延迟优化" else { return false }
    guard r4.tentative.isEmpty else { return false }

    // English space-aware stitching check
    let en = TranscriptStitcher()
    _ = en.ingest(snapshot: "hello world", isFinal: true)
    let en2 = en.ingest(snapshot: "world next", isFinal: true)
    guard en2.committed == "hello world next" else { return false }
    return true
}

func runSelfCheck(localeId: String) -> Int32 {
    let bundleId = Bundle.main.bundleIdentifier ?? ""
    let usage = (Bundle.main.object(forInfoDictionaryKey: "NSSpeechRecognitionUsageDescription") as? String) ?? ""
    let recognizer = SFSpeechRecognizer(locale: Locale(identifier: localeId))
    let stitchOk = runStitchSelfTest()

    let report = SelfCheckReport(
        ok: stitchOk,
        helper: "VotypeAppleSpeech",
        bundleIdentifier: bundleId,
        usageDescriptionPresent: !usage.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
        locale: localeId,
        recognizerAvailable: recognizer?.isAvailable ?? false,
        supportsOnDevice: recognizer?.supportsOnDeviceRecognition ?? false,
        stitcherVerified: stitchOk
    )
    emitJson(report)
    return stitchOk ? 0 : 1
}

/// Streams raw 16 kHz mono f32 LE PCM from stdin into on-device `SFSpeechRecognizer`
/// and emits stitched `TranscriptDeltaEvent` JSONL lines.
func runStreamSession(localeId: String, sampleRate: Double) -> Int32 {
    guard let recognizer = SFSpeechRecognizer(locale: Locale(identifier: localeId)) else {
        emitJson(TranscriptDeltaEvent(
            kind: "error", committed: "", tentative: "", isFinal: true, revision: 0,
            locale: localeId, onDevice: false, message: "unsupported locale \(localeId)"
        ))
        return 2
    }

    let request = SFSpeechAudioBufferRecognitionRequest()
    request.shouldReportPartialResults = true
    if recognizer.supportsOnDeviceRecognition {
        request.requiresOnDeviceRecognition = true
    }

    let stitcher = TranscriptStitcher()
    let semaphore = DispatchSemaphore(value: 0)

    let task = recognizer.recognitionTask(with: request) { result, error in
        if let result = result {
            let txt = result.bestTranscription.formattedString
            let delta = stitcher.ingest(snapshot: txt, isFinal: result.isFinal)
            emitJson(TranscriptDeltaEvent(
                kind: "delta",
                committed: delta.committed,
                tentative: delta.tentative,
                isFinal: result.isFinal,
                revision: delta.revision,
                locale: localeId,
                onDevice: recognizer.supportsOnDeviceRecognition,
                message: nil
            ))
            if result.isFinal {
                semaphore.signal()
            }
        }
        if let error = error {
            emitJson(TranscriptDeltaEvent(
                kind: "error",
                committed: stitcher.fullText(),
                tentative: "",
                isFinal: true,
                revision: 0,
                locale: localeId,
                onDevice: recognizer.supportsOnDeviceRecognition,
                message: error.localizedDescription
            ))
            semaphore.signal()
        }
    }

    guard let format = AVAudioFormat(commonFormat: .pcmFormatFloat32, sampleRate: sampleRate, channels: 1, interleaved: false) else {
        task.cancel()
        return 3
    }

    let stdinHandle = FileHandle.standardInput
    let chunkBytes = 1600 * MemoryLayout<Float>.size // 100 ms @ 16 kHz
    while true {
        let data = stdinHandle.readData(ofLength: chunkBytes)
        if data.isEmpty { break }
        let frameCount = UInt32(data.count / MemoryLayout<Float>.size)
        guard frameCount > 0, let pcmBuf = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frameCount) else {
            continue
        }
        pcmBuf.frameLength = frameCount
        if let dst = pcmBuf.floatChannelData?[0] {
            data.withUnsafeBytes { raw in
                if let src = raw.baseAddress?.assumingMemoryBound(to: Float.self) {
                    dst.update(from: src, count: Int(frameCount))
                }
            }
            request.append(pcmBuf)
        }
    }

    request.endAudio()
    _ = semaphore.wait(timeout: .now() + 8.0)
    task.finish()
    return 0
}

struct StitchCheckReport: Encodable {
    let ok: Bool
    let check: String
}

@main
struct VotypeAppleSpeechMain {
    static func main() {
        let args = CommandLine.arguments
        var localeId = "zh-CN"
        var sampleRate = 16000.0
        var mode = "self-check"

        var i = 1
        while i < args.count {
            switch args[i] {
            case "--self-check":
                mode = "self-check"
            case "--stitch-check":
                mode = "stitch-check"
            case "--stream":
                mode = "stream"
            case "--locale":
                if i + 1 < args.count { localeId = args[i + 1]; i += 1 }
            case "--sample-rate":
                if i + 1 < args.count { sampleRate = Double(args[i + 1]) ?? 16000.0; i += 1 }
            default:
                break
            }
            i += 1
        }

        switch mode {
        case "stitch-check":
            let ok = runStitchSelfTest()
            emitJson(StitchCheckReport(ok: ok, check: "stitch"))
            exit(ok ? 0 : 1)
        case "stream":
            exit(runStreamSession(localeId: localeId, sampleRate: sampleRate))
        default:
            exit(runSelfCheck(localeId: localeId))
        }
    }
}
