//  AutoChoreoKitTests.swift
//  AutoChoreoKitTests
//
//  Swift 6 (.v6) / macOS 14+
//  Clean-room test suite. Zero `@unchecked Sendable`, zero warning suppression.

import CoreGraphics
import Foundation
import NLECoreClient
import XCTest

@testable import AutoChoreoKit

// MARK: - Helpers

private func focusObservation(
    centerX: Double,
    centerY: Double,
    timeSeconds: Double,
    size: Double = 0.2,
    confidence: Double = 0.9,
    source: String = "face"
) -> FocusObservation {
    FocusObservation(
        timeMicros: I64Micros(seconds: timeSeconds),
        rect: NormalizedRect(
            x: centerX - size / 2,
            y: centerY - size / 2,
            width: size,
            height: size
        ),
        confidence: confidence,
        source: source
    )
}

private func syntheticImage(width: Int = 128, height: Int = 128) -> CGImage? {
    let colorSpace = CGColorSpaceCreateDeviceRGB()
    guard let context = CGContext(
        data: nil,
        width: width,
        height: height,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: colorSpace,
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else { return nil }

    context.setFillColor(red: 0.10, green: 0.12, blue: 0.18, alpha: 1.0)
    context.fill(CGRect(x: 0, y: 0, width: width, height: height))
    context.setFillColor(red: 0.92, green: 0.90, blue: 0.86, alpha: 1.0)
    context.fill(CGRect(x: 24, y: 40, width: 80, height: 14))

    return context.makeImage()
}

private func assertViewportContained(
    _ keyframe: CameraKeyframe,
    file: StaticString = #filePath,
    line: UInt = #line
) {
    let halfWidth = 0.5 / keyframe.zoom
    let halfHeight = 0.5 / keyframe.zoom
    XCTAssertGreaterThanOrEqual(keyframe.zoom, 1.0, "zoom below 1.0", file: file, line: line)
    XCTAssertGreaterThanOrEqual(keyframe.centerX, halfWidth - 1e-12, "centerX under left edge", file: file, line: line)
    XCTAssertLessThanOrEqual(keyframe.centerX, 1.0 - halfWidth + 1e-12, "centerX over right edge", file: file, line: line)
    XCTAssertGreaterThanOrEqual(keyframe.centerY, halfHeight - 1e-12, "centerY under top edge", file: file, line: line)
    XCTAssertLessThanOrEqual(keyframe.centerY, 1.0 - halfHeight + 1e-12, "centerY over bottom edge", file: file, line: line)
}

// MARK: - Tests

final class AutoChoreoKitTests: XCTestCase {

    // 1. Empty focus input produces full-screen bookends only.
    func testEmptyFocusUsesFullScreenBookends() {
        XCTAssertEqual(
            ChoreoStyle.allCases.map(\.rawValue),
            ["push", "reveal", "slide", "drift", "spotlight", "overview"]
        )
        XCTAssertEqual(ChoreoAmplitude.allCases.map(\.rawValue), ["subtle", "balanced", "bold"])
        XCTAssertEqual(ChoreoAmplitude.subtle.maxZoom, 1.45, accuracy: 1e-12)
        XCTAssertEqual(ChoreoAmplitude.balanced.maxZoom, 1.85, accuracy: 1e-12)
        XCTAssertEqual(ChoreoAmplitude.bold.maxZoom, 2.25, accuracy: 1e-12)

        let planner = ChoreoPathPlanner()
        let plan = planner.plan(
            clipId: "clip-empty",
            trackId: "track-v1",
            durationMicros: I64Micros(seconds: 10),
            observations: [],
            style: .push,
            amplitude: .balanced
        )

        XCTAssertEqual(plan.clipId, "clip-empty")
        XCTAssertEqual(plan.trackId, "track-v1")
        XCTAssertEqual(plan.focusCount, 0)
        XCTAssertEqual(plan.keyframes.count, 2)
        XCTAssertEqual(
            plan.keyframes.first,
            CameraKeyframe(timeMicros: I64Micros(0), centerX: 0.5, centerY: 0.5, zoom: 1.0, curve: "smooth")
        )
        XCTAssertEqual(
            plan.keyframes.last,
            CameraKeyframe(timeMicros: I64Micros(seconds: 10), centerX: 0.5, centerY: 0.5, zoom: 1.0, curve: "smooth")
        )

        let zeroDuration = planner.plan(
            clipId: "clip-zero",
            trackId: "track-v1",
            durationMicros: I64Micros(0),
            observations: [focusObservation(centerX: 0.4, centerY: 0.4, timeSeconds: 0.5)],
            style: .push,
            amplitude: .balanced
        )
        XCTAssertEqual(zeroDuration.focusCount, 0)
        XCTAssertEqual(zeroDuration.keyframes.count, 1)
    }

    // 2. Multiple observations cluster by time, filter confidence, and obey the deadzone.
    func testMultipleFocusClustersConfidenceAndDeadzone() {
        let planner = ChoreoPathPlanner()
        let observations = [
            // Out of order on purpose.
            focusObservation(centerX: 0.80, centerY: 0.25, timeSeconds: 9.4, confidence: 0.8),
            focusObservation(centerX: 0.42, centerY: 0.70, timeSeconds: 2.2, confidence: 0.8),
            // Below the 0.25 confidence floor.
            focusObservation(centerX: 0.20, centerY: 0.20, timeSeconds: 5.0, confidence: 0.10),
            // Area 0.81 exceeds the 0.65 ceiling.
            focusObservation(centerX: 0.50, centerY: 0.50, timeSeconds: 5.0, size: 0.9, confidence: 0.95),
            focusObservation(centerX: 0.80, centerY: 0.25, timeSeconds: 7.0, confidence: 0.8),
            focusObservation(centerX: 0.40, centerY: 0.70, timeSeconds: 1.0, confidence: 0.8),
            focusObservation(centerX: 0.80, centerY: 0.25, timeSeconds: 8.2, confidence: 0.8),
            focusObservation(centerX: 0.44, centerY: 0.70, timeSeconds: 3.4, confidence: 0.8)
        ]

        let plan = planner.plan(
            clipId: "clip-multi",
            trackId: "track-v1",
            durationMicros: I64Micros(seconds: 10),
            observations: observations,
            style: .push,
            amplitude: .balanced
        )

        XCTAssertEqual(plan.focusCount, 2)
        XCTAssertEqual(plan.keyframes.count, 4)
        XCTAssertEqual(plan.keyframes.map(\.timeMicros.rawValue), [0, 1_000_000, 7_000_000, 10_000_000])

        let first = plan.keyframes[1]
        XCTAssertEqual(first.zoom, 1.85, accuracy: 1e-12)
        XCTAssertEqual(first.centerX, (0.40 + 0.42 + 0.44) / 3, accuracy: 1e-9)
        XCTAssertEqual(first.centerY, 0.70, accuracy: 1e-9)

        for keyframe in plan.keyframes {
            assertViewportContained(keyframe)
        }

        // A second cluster only 0.01 away from the first falls inside the 0.03 deadzone.
        let suppressed = planner.plan(
            clipId: "clip-deadzone",
            trackId: "track-v1",
            durationMicros: I64Micros(seconds: 10),
            observations: [
                focusObservation(centerX: 0.41, centerY: 0.50, timeSeconds: 1.0, confidence: 0.8),
                focusObservation(centerX: 0.41, centerY: 0.50, timeSeconds: 2.2, confidence: 0.8),
                focusObservation(centerX: 0.41, centerY: 0.50, timeSeconds: 3.4, confidence: 0.8),
                focusObservation(centerX: 0.42, centerY: 0.50, timeSeconds: 6.0, confidence: 0.8),
                focusObservation(centerX: 0.42, centerY: 0.50, timeSeconds: 7.2, confidence: 0.8),
                focusObservation(centerX: 0.42, centerY: 0.50, timeSeconds: 8.4, confidence: 0.8)
            ],
            style: .push,
            amplitude: .balanced
        )
        XCTAssertEqual(suppressed.focusCount, 1)
        XCTAssertEqual(suppressed.keyframes.count, 3)
    }

    // 3. The visible viewport always stays inside the frame.
    func testViewportClampingAtFrameEdges() {
        let boldZoom = ChoreoAmplitude.bold.maxZoom
        let planner = ChoreoPathPlanner()
        let plan = planner.plan(
            clipId: "clip-edge",
            trackId: "track-v1",
            durationMicros: I64Micros(seconds: 6),
            observations: [
                focusObservation(centerX: 0.98, centerY: 0.02, timeSeconds: 2.0, size: 0.04, confidence: 0.9)
            ],
            style: .push,
            amplitude: .bold
        )

        XCTAssertEqual(plan.focusCount, 1)
        let focus = plan.keyframes[1]
        XCTAssertEqual(focus.zoom, boldZoom, accuracy: 1e-12)
        XCTAssertEqual(focus.centerX, 1.0 - 0.5 / boldZoom, accuracy: 1e-9)
        XCTAssertEqual(focus.centerY, 0.5 / boldZoom, accuracy: 1e-9)

        for keyframe in plan.keyframes {
            assertViewportContained(keyframe)
        }
        for step in 0...60 {
            let sampled = planner.sample(plan: plan, at: I64Micros(Int64(step) * 100_000))
            assertViewportContained(sampled)
        }
    }

    // 4. Sampling uses quintic easing with logarithmic zoom interpolation.
    func testSamplingUsesQuinticEaseAndLogarithmicZoom() {
        let planner = ChoreoPathPlanner()
        let plan = ChoreoPlan(
            clipId: "clip-sample",
            trackId: "track-v1",
            style: .push,
            amplitude: .balanced,
            keyframes: [
                CameraKeyframe(timeMicros: I64Micros(0), centerX: 0.5, centerY: 0.5, zoom: 1.0, curve: "smooth"),
                CameraKeyframe(timeMicros: I64Micros(1_000_000), centerX: 0.5, centerY: 0.5, zoom: 2.0, curve: "smooth")
            ],
            focusCount: 1
        )

        let midpoint = planner.sample(plan: plan, at: I64Micros(500_000))
        XCTAssertEqual(midpoint.zoom, 2.0.squareRoot(), accuracy: 1e-12)
        XCTAssertEqual(midpoint.centerX, 0.5, accuracy: 1e-12)
        XCTAssertEqual(midpoint.centerY, 0.5, accuracy: 1e-12)
        XCTAssertEqual(midpoint.timeMicros, I64Micros(500_000))

        // Quintic smooth step at p = 0.25 is 0.103515625.
        let quarter = planner.sample(plan: plan, at: I64Micros(250_000))
        let threeQuarter = planner.sample(plan: plan, at: I64Micros(750_000))
        XCTAssertEqual(log(quarter.zoom) / log(2.0), 0.103515625, accuracy: 1e-12)
        XCTAssertEqual(log(threeQuarter.zoom) / log(2.0), 1.0 - 0.103515625, accuracy: 1e-12)
        XCTAssertEqual(quarter.zoom * threeQuarter.zoom, 2.0, accuracy: 1e-12)

        // Before and after the keyframe range clamp to the endpoint values.
        let before = planner.sample(plan: plan, at: I64Micros(-1))
        XCTAssertEqual(before.centerX, 0.5, accuracy: 1e-12)
        XCTAssertEqual(before.zoom, 1.0, accuracy: 1e-12)
        let after = planner.sample(plan: plan, at: I64Micros(2_000_000))
        XCTAssertEqual(after.centerX, 0.5, accuracy: 1e-12)
        XCTAssertEqual(after.zoom, 2.0, accuracy: 1e-12)

        // Repeated calls are bit-identical.
        let firstPass = (0...16).map { planner.sample(plan: plan, at: I64Micros(Int64($0) * 62_500)) }
        let secondPass = (0...16).map { planner.sample(plan: plan, at: I64Micros(Int64($0) * 62_500)) }
        XCTAssertEqual(firstPass, secondPass)
    }

    // 5. The command compiler emits a deterministic updateClip command.
    func testCommandCompilerEmitsDeterministicUpdateClip() throws {
        let planner = ChoreoPathPlanner()
        let plan = planner.plan(
            clipId: "clip-9",
            trackId: "track-9",
            durationMicros: I64Micros(seconds: 10),
            observations: [
                focusObservation(centerX: 0.35, centerY: 0.60, timeSeconds: 1.0, confidence: 0.9),
                focusObservation(centerX: 0.35, centerY: 0.60, timeSeconds: 2.4, confidence: 0.9),
                focusObservation(centerX: 0.70, centerY: 0.30, timeSeconds: 7.0, confidence: 0.9),
                focusObservation(centerX: 0.70, centerY: 0.30, timeSeconds: 8.4, confidence: 0.9)
            ],
            style: .spotlight,
            amplitude: .bold
        )

        let compiler = ChoreoCommandCompiler()
        let command = compiler.compile(plan: plan, expectedRevision: 42)

        XCTAssertEqual(command.expectedRevision, 42)
        XCTAssertEqual(command.commandType, "timeline.update_clip")
        XCTAssertEqual(command.body["clipId"]?.stringValue, "clip-9")

        let patch = try XCTUnwrap(command.body["patch"]?.objectValue)
        let payload = try XCTUnwrap(patch["choreoPlan"]?.objectValue)
        XCTAssertEqual(payload["clipId"]?.stringValue, "clip-9")
        XCTAssertEqual(payload["trackId"]?.stringValue, "track-9")
        XCTAssertEqual(payload["style"]?.stringValue, "spotlight")
        XCTAssertEqual(payload["amplitude"]?.stringValue, "bold")
        XCTAssertEqual(payload["focusCount"]?.intValue, Int64(plan.focusCount))

        let keyframes = try XCTUnwrap(payload["keyframes"]?.arrayValue)
        XCTAssertEqual(keyframes.count, plan.keyframes.count)
        for (index, keyframe) in plan.keyframes.enumerated() {
            let encoded = try XCTUnwrap(keyframes[index].objectValue)
            XCTAssertEqual(encoded["timeMicros"]?.stringValue, keyframe.timeMicros.description)
            XCTAssertEqual(encoded["centerX"]?.doubleValue, keyframe.centerX)
            XCTAssertEqual(encoded["centerY"]?.doubleValue, keyframe.centerY)
            XCTAssertEqual(encoded["zoom"]?.doubleValue, keyframe.zoom)
            XCTAssertEqual(encoded["curve"]?.stringValue, keyframe.curve)
        }

        let repeated = compiler.compile(plan: plan, expectedRevision: 42)
        XCTAssertEqual(repeated, command)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        XCTAssertEqual(try encoder.encode(command), try encoder.encode(repeated))

        let nextRevision = compiler.compile(plan: plan, expectedRevision: 43)
        XCTAssertNotEqual(nextRevision, command)
        XCTAssertEqual(nextRevision.body["patch"], command.body["patch"])
    }

    // 6. Vision analysis smoke test on a synthetic CGImage.
    func testVisionFocusAnalyzerSmokeOnSyntheticImage() async throws {
        guard let image = syntheticImage() else {
            XCTFail("Unable to synthesize a CGImage")
            return
        }

        let analyzer = VisionFocusAnalyzer()
        let time = I64Micros(seconds: 1)
        let observations: [FocusObservation]
        do {
            observations = try await analyzer.analyze(cgImage: image, at: time)
        } catch {
            throw XCTSkip("Vision analysis unavailable in this environment: \(error)")
        }

        for observation in observations {
            XCTAssertEqual(observation.timeMicros, time)
            XCTAssertTrue(["face", "text"].contains(observation.source))
            XCTAssertGreaterThanOrEqual(observation.confidence, 0.0)
            XCTAssertLessThanOrEqual(observation.confidence, 1.0)
            XCTAssertGreaterThan(observation.rect.width, 0.0)
            XCTAssertGreaterThan(observation.rect.height, 0.0)
            XCTAssertGreaterThanOrEqual(observation.rect.x, 0.0)
            XCTAssertGreaterThanOrEqual(observation.rect.y, 0.0)
            XCTAssertLessThanOrEqual(observation.rect.x + observation.rect.width, 1.0 + 1e-9)
            XCTAssertLessThanOrEqual(observation.rect.y + observation.rect.height, 1.0 + 1e-9)
        }

        let priorities = observations.map { $0.source == "face" ? 1 : 0 }
        XCTAssertEqual(priorities, priorities.sorted(by: >))

        let planner = ChoreoPathPlanner()
        let plan = planner.plan(
            clipId: "clip-vision",
            trackId: "track-v1",
            durationMicros: I64Micros(seconds: 4),
            observations: observations,
            style: .push,
            amplitude: .balanced
        )
        XCTAssertEqual(plan.keyframes.first?.zoom, 1.0)
        XCTAssertEqual(plan.keyframes.last?.zoom, 1.0)
        XCTAssertGreaterThanOrEqual(plan.keyframes.count, 2)
        for keyframe in plan.keyframes {
            assertViewportContained(keyframe)
        }
    }
}
