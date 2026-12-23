//  TranscriptCutKit.swift
//  TranscriptCutKit
//
//  Swift 6 (.v6) / macOS 14+
//  Clean-room implementation. Zero `@unchecked Sendable`, zero warning suppression.

import Foundation
import NLECoreClient

// MARK: - PauseProfile

/// Silence-removal sensitivity profile. Thresholds and buffers are in microseconds.
public enum PauseProfile: String, CaseIterable, Identifiable, Codable, Sendable {
    case gentle
    case balanced
    case tight

    public var id: String { rawValue }

    /// Minimum silent gap that qualifies for removal.
    public var minPauseMicros: I64Micros {
        switch self {
        case .gentle:
            return I64Micros(800_000)
        case .balanced:
            return I64Micros(300_000)
        case .tight:
            return I64Micros(160_000)
        }
    }

    /// Buffer kept immediately after the preceding word.
    public var leadingBufferMicros: I64Micros {
        switch self {
        case .gentle:
            return I64Micros(60_000)
        case .balanced:
            return I64Micros(40_000)
        case .tight:
            return I64Micros(30_000)
        }
    }

    /// Buffer kept immediately before the following word.
    public var trailingBufferMicros: I64Micros {
        switch self {
        case .gentle:
            return I64Micros(140_000)
        case .balanced:
            return I64Micros(100_000)
        case .tight:
            return I64Micros(70_000)
        }
    }
}

// MARK: - Transcript primitives

public struct TranscriptWord: Identifiable, Equatable, Codable, Sendable {
    public let id: String
    public let text: String
    public let startMicros: I64Micros
    public let endMicros: I64Micros
    public let isDeleted: Bool
    public let deletionReason: String?

    public init(
        id: String,
        text: String,
        startMicros: I64Micros,
        endMicros: I64Micros,
        isDeleted: Bool = false,
        deletionReason: String? = nil
    ) {
        self.id = id
        self.text = text
        self.startMicros = startMicros
        self.endMicros = endMicros
        self.isDeleted = isDeleted
        self.deletionReason = deletionReason
    }
}

public struct CutInterval: Equatable, Codable, Sendable {
    public let startMicros: I64Micros
    public let endMicros: I64Micros
    public let reason: String

    public init(startMicros: I64Micros, endMicros: I64Micros, reason: String) {
        self.startMicros = startMicros
        self.endMicros = endMicros
        self.reason = reason
    }

    public var durationMicros: Int64 {
        endMicros.rawValue - startMicros.rawValue
    }
}

public struct TranscriptDocument: Equatable, Codable, Sendable {
    public let clipId: String
    public let trackId: String
    public let words: [TranscriptWord]

    public init(clipId: String, trackId: String, words: [TranscriptWord]) {
        self.clipId = clipId
        self.trackId = trackId
        self.words = words
    }

    /// Demo transcript containing a >1s long pause and a repeated NG sentence.
    public static func sampleDemo(
        clipId: String = "clip-1",
        trackId: String = "track-v1"
    ) -> TranscriptDocument {
        var words: [TranscriptWord] = []

        func add(_ id: String, _ text: String, _ start: Int64, _ end: Int64) {
            words.append(
                TranscriptWord(
                    id: id,
                    text: text,
                    startMicros: I64Micros(start),
                    endMicros: I64Micros(end)
                )
            )
        }

        // First take of the NG sentence.
        add("w1", "Today", 0, 300_000)
        add("w2", "we", 300_000, 500_000)
        add("w3", "are", 500_000, 700_000)
        add("w4", "going", 700_000, 1_100_000)
        add("w5", "to", 1_100_000, 1_300_000)
        add("w6", "build", 1_300_000, 1_600_000)
        add("w7", "a", 1_600_000, 1_750_000)
        add("w8", "timeline.", 1_750_000, 2_600_000)

        // 1.2s pause, then the retake that should be kept.
        add("w9", "Today", 3_800_000, 4_100_000)
        add("w10", "we", 4_100_000, 4_300_000)
        add("w11", "are", 4_300_000, 4_500_000)
        add("w12", "going", 4_500_000, 4_900_000)
        add("w13", "to", 4_900_000, 5_100_000)
        add("w14", "build", 5_100_000, 5_400_000)
        add("w15", "a", 5_400_000, 5_550_000)
        add("w16", "timeline.", 5_550_000, 6_400_000)

        // 1.6s long pause before the next sentence.
        add("w17", "Let's", 8_000_000, 8_300_000)
        add("w18", "start", 8_300_000, 8_600_000)
        add("w19", "with", 8_600_000, 8_800_000)
        add("w20", "the", 8_800_000, 9_000_000)
        add("w21", "intro.", 9_000_000, 9_600_000)

        return TranscriptDocument(clipId: clipId, trackId: trackId, words: words)
    }
}

// MARK: - SilenceSegmenter

public struct SilenceSegmenter: Sendable {
    public init() {}

    /// Detects silent gaps between active words and returns trimmable cut intervals.
    public func detectPauses(in words: [TranscriptWord], profile: PauseProfile) -> [CutInterval] {
        let active = words
            .filter { !$0.isDeleted }
            .sorted { $0.startMicros < $1.startMicros }

        guard active.count >= 2 else { return [] }

        let minPause = profile.minPauseMicros.rawValue
        let leading = profile.leadingBufferMicros.rawValue
        let trailing = profile.trailingBufferMicros.rawValue

        var intervals: [CutInterval] = []

        for index in 1..<active.count {
            let previous = active[index - 1]
            let next = active[index]

            let gapStart = previous.endMicros.rawValue
            let gapEnd = next.startMicros.rawValue
            let gap = gapEnd - gapStart

            guard gap >= minPause else { continue }

            let cutStart = gapStart + leading
            let cutEnd = gapEnd - trailing
            guard cutEnd > cutStart else { continue }

            intervals.append(
                CutInterval(
                    startMicros: I64Micros(cutStart),
                    endMicros: I64Micros(cutEnd),
                    reason: "silence"
                )
            )
        }

        return mergeIntervals(intervals)
    }
}

// MARK: - RetakeDetector

public struct RetakeDetector: Sendable {
    private static let sentencePauseMicros: Int64 = 350_000
    private static let maxRetakeGapMicros: Int64 = 15_000_000
    private static let similarityThreshold: Double = 0.6

    private struct Sentence {
        let tokens: [String]
        let startMicros: Int64
        let endMicros: Int64
    }

    public init() {}

    /// Splits active words into sentences by punctuation/pause, then removes earlier
    /// takes when a later sentence is similar (Jaccard or prefix >= 0.6) and nearby.
    public func detectRetakes(in words: [TranscriptWord]) -> [CutInterval] {
        let active = words
            .filter { !$0.isDeleted }
            .sorted { $0.startMicros < $1.startMicros }

        guard active.count >= 2 else { return [] }

        var sentences: [Sentence] = []
        var currentTokens: [String] = []
        var currentStart: Int64 = 0
        var currentEnd: Int64 = 0

        func flushSentence() {
            guard !currentTokens.isEmpty else { return }
            sentences.append(
                Sentence(
                    tokens: currentTokens,
                    startMicros: currentStart,
                    endMicros: currentEnd
                )
            )
            currentTokens.removeAll(keepingCapacity: true)
        }

        for (index, word) in active.enumerated() {
            let wordStart = word.startMicros.rawValue
            let wordEnd = word.endMicros.rawValue

            if currentTokens.isEmpty {
                currentStart = wordStart
            } else {
                let previous = active[index - 1]
                let gap = wordStart - previous.endMicros.rawValue
                if gap >= Self.sentencePauseMicros || endsSentence(previous.text) {
                    flushSentence()
                    currentStart = wordStart
                }
            }

            currentTokens.append(contentsOf: tokenize(word.text))
            currentEnd = wordEnd

            if endsSentence(word.text) {
                flushSentence()
            }
        }
        flushSentence()

        guard sentences.count >= 2 else { return [] }

        var deleted = Array(repeating: false, count: sentences.count)

        for earlierIndex in 0..<sentences.count {
            let earlier = sentences[earlierIndex]
            for laterIndex in (earlierIndex + 1)..<sentences.count {
                let later = sentences[laterIndex]
                let gap = later.startMicros - earlier.endMicros
                guard later.startMicros >= earlier.endMicros, gap <= Self.maxRetakeGapMicros else {
                    continue
                }
                let score = similarity(earlier.tokens, later.tokens)
                if score >= Self.similarityThreshold {
                    deleted[earlierIndex] = true
                    break
                }
            }
        }

        var intervals: [CutInterval] = []
        for (index, isDeleted) in deleted.enumerated() where isDeleted {
            let sentence = sentences[index]
            intervals.append(
                CutInterval(
                    startMicros: I64Micros(sentence.startMicros),
                    endMicros: I64Micros(sentence.endMicros),
                    reason: "retake"
                )
            )
        }

        return mergeIntervals(intervals)
    }

    private func endsSentence(_ text: String) -> Bool {
        guard let last = text.last else { return false }
        return ".!?。！？".contains(last)
    }

    private func tokenize(_ text: String) -> [String] {
        text
            .lowercased()
            .components(separatedBy: CharacterSet.alphanumerics.inverted)
            .filter { !$0.isEmpty }
    }

    private func similarity(_ lhs: [String], _ rhs: [String]) -> Double {
        guard !lhs.isEmpty, !rhs.isEmpty else { return 0 }

        let lhsSet = Set(lhs)
        let rhsSet = Set(rhs)
        let intersection = lhsSet.intersection(rhsSet).count
        let union = lhsSet.union(rhsSet).count
        let jaccard = union > 0 ? Double(intersection) / Double(union) : 0

        var commonPrefix = 0
        for (left, right) in zip(lhs, rhs) {
            if left == right {
                commonPrefix += 1
            } else {
                break
            }
        }
        let maxLength = max(lhs.count, rhs.count)
        let prefix = maxLength > 0 ? Double(commonPrefix) / Double(maxLength) : 0

        return max(jaccard, prefix)
    }
}

// MARK: - TranscriptCutCompiler

public struct TranscriptCutCompiler: Sendable {
    private let retakeDetector = RetakeDetector()

    public init() {}

    /// Marks earlier takes as deleted in the returned document when `removeRetakes` is true.
    public func applyAutoFilter(
        to doc: TranscriptDocument,
        profile: PauseProfile,
        removeRetakes: Bool
    ) -> TranscriptDocument {
        _ = profile
        guard removeRetakes else { return doc }

        let retakeIntervals = retakeDetector.detectRetakes(in: doc.words)
        guard !retakeIntervals.isEmpty else { return doc }

        let updated = doc.words.map { word -> TranscriptWord in
            guard !word.isDeleted else { return word }

            let isCovered = retakeIntervals.contains { interval in
                word.startMicros.rawValue >= interval.startMicros.rawValue &&
                word.endMicros.rawValue <= interval.endMicros.rawValue
            }
            guard isCovered else { return word }

            return TranscriptWord(
                id: word.id,
                text: word.text,
                startMicros: word.startMicros,
                endMicros: word.endMicros,
                isDeleted: true,
                deletionReason: "retake"
            )
        }

        return TranscriptDocument(
            clipId: doc.clipId,
            trackId: doc.trackId,
            words: updated
        )
    }

    /// Returns cut intervals for contiguous runs of deleted words.
    public func compileRemovedIntervals(from doc: TranscriptDocument) -> [CutInterval] {
        let sorted = doc.words.sorted { $0.startMicros < $1.startMicros }
        var intervals: [CutInterval] = []

        var runStart: Int64?
        var runEnd: Int64 = 0
        var runReason: String = "removed"

        func flushRun() {
            guard let start = runStart else { return }
            if runEnd > start {
                intervals.append(
                    CutInterval(
                        startMicros: I64Micros(start),
                        endMicros: I64Micros(runEnd),
                        reason: runReason
                    )
                )
            }
            runStart = nil
        }

        for word in sorted {
            if word.isDeleted {
                if runStart == nil {
                    runStart = word.startMicros.rawValue
                    runEnd = word.endMicros.rawValue
                    runReason = word.deletionReason ?? "removed"
                } else {
                    runEnd = max(runEnd, word.endMicros.rawValue)
                }
            } else {
                flushRun()
            }
        }
        flushRun()

        return mergeIntervals(intervals)
    }

    /// Compiles deleted intervals in reverse chronological order into a single
    /// atomic transaction of `rippleRemove` commands. Returns nil when nothing is deleted.
    public func compileEditorCommand(
        from doc: TranscriptDocument,
        expectedRevision: UInt64
    ) -> EditorCommand? {
        let intervals = compileRemovedIntervals(from: doc)
        guard !intervals.isEmpty else { return nil }

        let ordered = intervals.sorted { lhs, rhs in
            if lhs.startMicros != rhs.startMicros {
                return lhs.startMicros > rhs.startMicros
            }
            return lhs.endMicros > rhs.endMicros
        }

        let commands = ordered.enumerated().map { index, interval in
            EditorCommand.rippleRemove(
                expectedRevision: expectedRevision,
                trackId: doc.trackId,
                startMicros: interval.startMicros,
                endMicros: interval.endMicros,
                commandId: "transcript-cut-\(index)-\(interval.startMicros.rawValue)"
            )
        }

        return EditorCommand.transaction(
            expectedRevision: expectedRevision,
            commands: commands,
            commandId: "transcript-\(doc.clipId)-\(expectedRevision)"
        )
    }
}

// MARK: - ScriptAligner

public struct ScriptAligner: Sendable {
    public init() {}

    /// Aligns transcript words to a reference script using token-level LCS.
    /// If the match rate is below 0.5, the input is returned unchanged.
    /// Original timestamps and identifiers are always preserved.
    public func align(words: [TranscriptWord], referenceScript: String) -> [TranscriptWord] {
        guard !words.isEmpty else { return words }

        let referenceParts = referenceScript
            .components(separatedBy: .whitespacesAndNewlines)
            .compactMap { part -> (original: String, normalized: String)? in
                let normalized = normalizeWord(part)
                guard !normalized.isEmpty else { return nil }
                return (part, normalized)
            }

        guard !referenceParts.isEmpty else { return words }

        let referenceTokens = referenceParts.map(\.normalized)
        let referenceOriginals = referenceParts.map(\.original)
        let wordTokens = words.map { normalizeWord($0.text) }

        let rowCount = wordTokens.count
        let columnCount = referenceTokens.count
        var dp = Array(
            repeating: Array(repeating: 0, count: columnCount + 1),
            count: rowCount + 1
        )

        if rowCount > 0 && columnCount > 0 {
            for row in stride(from: rowCount - 1, through: 0, by: -1) {
                for column in stride(from: columnCount - 1, through: 0, by: -1) {
                    if wordTokens[row] == referenceTokens[column] {
                        dp[row][column] = dp[row + 1][column + 1] + 1
                    } else {
                        dp[row][column] = max(dp[row + 1][column], dp[row][column + 1])
                    }
                }
            }
        }

        var matchedReferenceIndex: [Int: Int] = [:]
        var row = 0
        var column = 0
        while row < rowCount && column < columnCount {
            if wordTokens[row] == referenceTokens[column] {
                matchedReferenceIndex[row] = column
                row += 1
                column += 1
            } else if dp[row + 1][column] >= dp[row][column + 1] {
                row += 1
            } else {
                column += 1
            }
        }

        let matchRate = Double(matchedReferenceIndex.count) / Double(rowCount)
        guard matchRate >= 0.5 else { return words }

        return words.enumerated().map { index, word in
            guard let referenceIndex = matchedReferenceIndex[index] else {
                return word
            }
            return TranscriptWord(
                id: word.id,
                text: referenceOriginals[referenceIndex],
                startMicros: word.startMicros,
                endMicros: word.endMicros,
                isDeleted: word.isDeleted,
                deletionReason: word.deletionReason
            )
        }
    }

    private func normalizeWord(_ text: String) -> String {
        text
            .lowercased()
            .components(separatedBy: CharacterSet.alphanumerics.inverted)
            .joined()
    }
}

// MARK: - Audio polish

public enum AudioPolishPreset: String, CaseIterable, Identifiable, Codable, Sendable {
    case broadcastLoudnorm
    case podcastVoice
    case cleanDenoise
    case extractDialogue

    public var id: String { rawValue }
}

public struct AudioPolishPipeline: Sendable {
    public init() {}

    public func targetLUFS(for preset: AudioPolishPreset) -> Double {
        switch preset {
        case .broadcastLoudnorm:
            return -16
        case .podcastVoice:
            return -16
        case .cleanDenoise:
            return -16
        case .extractDialogue:
            return -16
        }
    }

    public func ffmpegArguments(
        inputPath: String,
        outputPath: String,
        preset: AudioPolishPreset
    ) -> [String] {
        let filter: String
        switch preset {
        case .broadcastLoudnorm:
            filter = "loudnorm=I=-16:TP=-1.5:LRA=11"
        case .podcastVoice:
            filter = "highpass=f=80,lowpass=f=12000,loudnorm=I=-16:TP=-1.5:LRA=11"
        case .cleanDenoise:
            filter = "afftdn=nf=-25,loudnorm=I=-16:TP=-1.5:LRA=11"
        case .extractDialogue:
            filter = "highpass=f=100,lowpass=f=8000,afftdn=nf=-30,loudnorm=I=-16:TP=-1.5:LRA=11"
        }

        return [
            "-i", inputPath,
            "-af", filter,
            "-c:v", "copy",
            outputPath
        ]
    }
}

// MARK: - Interval helpers

private func mergeIntervals(_ intervals: [CutInterval]) -> [CutInterval] {
    guard intervals.count > 1 else { return intervals }

    let sorted = intervals.sorted { lhs, rhs in
        if lhs.startMicros != rhs.startMicros {
            return lhs.startMicros < rhs.startMicros
        }
        return lhs.endMicros < rhs.endMicros
    }

    var merged: [CutInterval] = []
    merged.reserveCapacity(sorted.count)

    for interval in sorted {
        if let last = merged.last, interval.startMicros.rawValue <= last.endMicros.rawValue {
            let end = max(last.endMicros.rawValue, interval.endMicros.rawValue)
            merged[merged.count - 1] = CutInterval(
                startMicros: last.startMicros,
                endMicros: I64Micros(end),
                reason: last.reason
            )
        } else {
            merged.append(interval)
        }
    }

    return merged
}
