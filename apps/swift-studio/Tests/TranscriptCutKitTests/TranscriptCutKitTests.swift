//  TranscriptCutKitTests.swift
//  TranscriptCutKitTests

import XCTest
import NLECoreClient
import TranscriptCutKit

final class TranscriptCutKitTests: XCTestCase {
    private func word(
        _ id: String,
        _ text: String,
        _ start: Int64,
        _ end: Int64
    ) -> TranscriptWord {
        TranscriptWord(
            id: id,
            text: text,
            startMicros: I64Micros(start),
            endMicros: I64Micros(end)
        )
    }

    func testSilencePauseProfiles() {
        let words = [
            word("w1", "one", 0, 100_000),
            word("w2", "two", 300_000, 400_000),      // 200 ms gap
            word("w3", "three", 900_000, 1_000_000),  // 500 ms gap
            word("w4", "four", 2_000_000, 2_100_000)  // 1000 ms gap
        ]

        let segmenter = SilenceSegmenter()

        let tight = segmenter.detectPauses(in: words, profile: .tight)
        let balanced = segmenter.detectPauses(in: words, profile: .balanced)
        let gentle = segmenter.detectPauses(in: words, profile: .gentle)

        XCTAssertEqual(tight.count, 3)
        XCTAssertEqual(balanced.count, 2)
        XCTAssertEqual(gentle.count, 1)

        XCTAssertEqual(gentle.first?.reason, "silence")
        XCTAssertEqual(gentle.first?.startMicros, I64Micros(1_060_000))
        XCTAssertEqual(gentle.first?.endMicros, I64Micros(1_860_000))
    }

    func testRetakeDetectionKeepsLastTake() {
        let doc = TranscriptDocument.sampleDemo(clipId: "clip-1", trackId: "track-v1")
        let detector = RetakeDetector()

        let retakes = detector.detectRetakes(in: doc.words)
        XCTAssertEqual(retakes.count, 1)
        XCTAssertEqual(retakes.first?.reason, "retake")
        XCTAssertEqual(retakes.first?.startMicros, I64Micros(0))
        XCTAssertEqual(retakes.first?.endMicros, I64Micros(2_600_000))

        let compiler = TranscriptCutCompiler()
        let filtered = compiler.applyAutoFilter(
            to: doc,
            profile: .balanced,
            removeRetakes: true
        )

        let deleted = filtered.words.filter { $0.isDeleted }
        XCTAssertEqual(deleted.count, 8)
        XCTAssertTrue(deleted.allSatisfy { $0.deletionReason == "retake" })

        // Earlier take is deleted, last take remains.
        XCTAssertEqual(filtered.words.first { $0.id == "w8" }?.isDeleted, true)
        XCTAssertEqual(filtered.words.first { $0.id == "w16" }?.isDeleted, false)
    }

    func testReverseRippleRemoveTransaction() {
        let doc = TranscriptDocument(
            clipId: "clip-1",
            trackId: "track-v1",
            words: [
                word("w1", "keep", 0, 100_000),
                TranscriptWord(
                    id: "w2",
                    text: "cut",
                    startMicros: I64Micros(200_000),
                    endMicros: I64Micros(300_000),
                    isDeleted: true,
                    deletionReason: "retake"
                ),
                word("w3", "keep", 400_000, 500_000),
                TranscriptWord(
                    id: "w4",
                    text: "cut",
                    startMicros: I64Micros(600_000),
                    endMicros: I64Micros(700_000),
                    isDeleted: true,
                    deletionReason: "retake"
                )
            ]
        )

        let compiler = TranscriptCutCompiler()

        let intervals = compiler.compileRemovedIntervals(from: doc)
        XCTAssertEqual(intervals.map { $0.startMicros.rawValue }, [200_000, 600_000])
        XCTAssertEqual(intervals.map { $0.endMicros.rawValue }, [300_000, 700_000])

        guard let command = compiler.compileEditorCommand(from: doc, expectedRevision: 7) else {
            XCTFail("Expected a transaction command")
            return
        }

        XCTAssertEqual(command.expectedRevision, 7)
        XCTAssertEqual(command.commandType, "transaction.apply")
        XCTAssertEqual(command.body["mode"]?.stringValue, "all_or_nothing")

        let commands = command.body["commands"]?.arrayValue ?? []
        XCTAssertEqual(commands.count, 2)

        let firstBody = commands.first?.objectValue
        XCTAssertEqual(firstBody?["type"]?.stringValue, "timeline.ripple_remove")
        XCTAssertEqual(firstBody?["trackId"]?.stringValue, "track-v1")
        XCTAssertEqual(firstBody?["startMicros"]?.stringValue, "600000")
        XCTAssertEqual(firstBody?["endMicros"]?.stringValue, "700000")

        let secondBody = commands.dropFirst().first?.objectValue
        XCTAssertEqual(secondBody?["type"]?.stringValue, "timeline.ripple_remove")
        XCTAssertEqual(secondBody?["startMicros"]?.stringValue, "200000")
        XCTAssertEqual(secondBody?["endMicros"]?.stringValue, "300000")

        let cleanDoc = TranscriptDocument(
            clipId: "clip-1",
            trackId: "track-v1",
            words: [word("w1", "keep", 0, 100_000)]
        )
        XCTAssertNil(compiler.compileEditorCommand(from: cleanDoc, expectedRevision: 1))
    }

    func testScriptAligner() {
        let input = [
            word("a", "hello", 100, 300),
            word("b", "world", 400, 700)
        ]

        let aligner = ScriptAligner()
        let aligned = aligner.align(words: input, referenceScript: "Hello world")

        XCTAssertEqual(aligned.count, 2)
        XCTAssertEqual(aligned[0].text, "Hello")
        XCTAssertEqual(aligned[1].text, "world")
        XCTAssertEqual(aligned[0].startMicros, I64Micros(100))
        XCTAssertEqual(aligned[1].endMicros, I64Micros(700))
        XCTAssertEqual(aligned[0].id, "a")
        XCTAssertEqual(aligned[1].id, "b")

        let lowMatch = aligner.align(words: input, referenceScript: "completely different")
        XCTAssertEqual(lowMatch, input)
    }

    func testAudioPolishPipeline() {
        let pipeline = AudioPolishPipeline()

        for preset in AudioPolishPreset.allCases {
            XCTAssertEqual(pipeline.targetLUFS(for: preset), -16, accuracy: 0.0001)

            let args = pipeline.ffmpegArguments(
                inputPath: "/tmp/input.wav",
                outputPath: "/tmp/output.wav",
                preset: preset
            )
            XCTAssertTrue(args.contains("-i"))
            XCTAssertTrue(args.contains("/tmp/input.wav"))
            XCTAssertTrue(args.contains("-c:v"))
            XCTAssertTrue(args.contains("copy"))
            XCTAssertEqual(args.last, "/tmp/output.wav")
        }

        let broadcast = pipeline.ffmpegArguments(
            inputPath: "in.wav",
            outputPath: "out.wav",
            preset: .broadcastLoudnorm
        ).joined(separator: " ")
        XCTAssertTrue(broadcast.contains("loudnorm=I=-16:TP=-1.5:LRA=11"))

        let clean = pipeline.ffmpegArguments(
            inputPath: "in.wav",
            outputPath: "out.wav",
            preset: .cleanDenoise
        ).joined(separator: " ")
        XCTAssertTrue(clean.contains("afftdn"))
    }
}
