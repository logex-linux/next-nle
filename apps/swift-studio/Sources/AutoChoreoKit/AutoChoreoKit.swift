//  AutoChoreoKit.swift
//  AutoChoreoKit
//
//  Swift 6 (.v6) / macOS 14+
//  Clean-room implementation. Zero `@unchecked Sendable`, zero warning suppression.

import CoreGraphics
import Foundation
import NLECoreClient
import Vision

// MARK: - Configuration

/// Camera movement vocabulary for automatic choreography.
public enum ChoreoStyle: String, CaseIterable, Identifiable, Codable, Sendable {
    case push
    case reveal
    case slide
    case drift
    case spotlight
    case overview

    public var id: String { rawValue }
}

/// Strength of the camera movement, expressed as an upper bound on zoom.
public enum ChoreoAmplitude: String, CaseIterable, Identifiable, Codable, Sendable {
    case subtle
    case balanced
    case bold

    public var id: String { rawValue }

    public var maxZoom: Double {
        switch self {
        case .subtle: return 1.45
        case .balanced: return 1.85
        case .bold: return 2.25
        }
    }
}

// MARK: - Data model

/// A single visual point of interest detected inside a frame.
public struct FocusObservation: Equatable, Codable, Sendable {
    public let timeMicros: I64Micros
    public let rect: NLENormalizedRect
    public let confidence: Double
    public let source: String

    public init(timeMicros: I64Micros, rect: NLENormalizedRect, confidence: Double, source: String) {
        self.timeMicros = timeMicros
        self.rect = rect
        self.confidence = confidence
        self.source = source
    }
}

/// One deterministic camera keyframe. `centerX`/`centerY` use a top-left origin
/// normalized space, matching `NLENormalizedRect`.
public struct CameraKeyframe: Equatable, Codable, Sendable {
    public let timeMicros: I64Micros
    public let centerX: Double
    public let centerY: Double
    public let zoom: Double
    public let curve: String

    public init(timeMicros: I64Micros, centerX: Double, centerY: Double, zoom: Double, curve: String) {
        self.timeMicros = timeMicros
        self.centerX = centerX
        self.centerY = centerY
        self.zoom = zoom
        self.curve = curve
    }
}

/// A full camera choreography for one clip.
public struct ChoreoPlan: Equatable, Codable, Sendable {
    public let clipId: String
    public let trackId: String
    public let style: ChoreoStyle
    public let amplitude: ChoreoAmplitude
    public let keyframes: [CameraKeyframe]
    public let focusCount: Int

    public init(
        clipId: String,
        trackId: String,
        style: ChoreoStyle,
        amplitude: ChoreoAmplitude,
        keyframes: [CameraKeyframe],
        focusCount: Int
    ) {
        self.clipId = clipId
        self.trackId = trackId
        self.style = style
        self.amplitude = amplitude
        self.keyframes = keyframes
        self.focusCount = focusCount
    }
}

// MARK: - Shared internal constants

/// Canonical `source` tags produced by `VisionFocusAnalyzer`.
enum ChoreoFocusSource {
    static let face = "face"
    static let text = "text"

    /// Faces dominate text when several observations collapse into one cluster.
    static func weight(for source: String) -> Double {
        source == face ? 1.0 : 0.5
    }

    /// Higher value sorts first when ordering observations of the same instant.
    static func priority(for source: String) -> Int {
        source == face ? 1 : 0
    }
}

/// Canonical keyframe curve identifiers.
enum ChoreoCurve {
    static let smooth = "smooth"
    static let hold = "hold"
}

// MARK: - Vision focus analyzer

/// Extracts focus observations (faces, then text lines) from a frame using Vision.
public actor VisionFocusAnalyzer {
    /// Text detections are down-weighted relative to faces so that a face wins
    /// any merge of competing observations in the same instant.
    private static let textConfidenceScale: Double = 0.75

    public init() {}

    public func analyze(cgImage: CGImage, at timeMicros: I64Micros) async throws -> [FocusObservation] {
        let faceRequest = VNDetectFaceRectanglesRequest()
        let textRequest = VNRecognizeTextRequest()
        textRequest.recognitionLevel = .fast
        textRequest.usesLanguageCorrection = false

        let handler = VNImageRequestHandler(cgImage: cgImage, options: [:])
        try handler.perform([faceRequest, textRequest])

        var observations: [FocusObservation] = []

        for face in faceRequest.results ?? [] {
            if let observation = Self.makeObservation(
                boundingBox: face.boundingBox,
                confidence: Double(face.confidence),
                source: ChoreoFocusSource.face,
                timeMicros: timeMicros
            ) {
                observations.append(observation)
            }
        }

        for text in textRequest.results ?? [] {
            let rawConfidence = text.topCandidates(1).first.map { Double($0.confidence) } ?? 0
            if let observation = Self.makeObservation(
                boundingBox: text.boundingBox,
                confidence: rawConfidence * Self.textConfidenceScale,
                source: ChoreoFocusSource.text,
                timeMicros: timeMicros
            ) {
                observations.append(observation)
            }
        }

        observations.sort { lhs, rhs in
            let leftPriority = ChoreoFocusSource.priority(for: lhs.source)
            let rightPriority = ChoreoFocusSource.priority(for: rhs.source)
            if leftPriority != rightPriority { return leftPriority > rightPriority }
            if lhs.confidence != rhs.confidence { return lhs.confidence > rhs.confidence }
            if lhs.rect.x != rhs.rect.x { return lhs.rect.x < rhs.rect.x }
            if lhs.rect.y != rhs.rect.y { return lhs.rect.y < rhs.rect.y }
            if lhs.rect.width != rhs.rect.width { return lhs.rect.width < rhs.rect.width }
            return lhs.rect.height < rhs.rect.height
        }

        return observations
    }

    /// Converts a Vision bounding box (bottom-left origin) into a top-left origin
    /// `NLENormalizedRect`, clamping the result into the unit square.
    private static func makeObservation(
        boundingBox: CGRect,
        confidence: Double,
        source: String,
        timeMicros: I64Micros
    ) -> FocusObservation? {
        let originX = Double(boundingBox.origin.x)
        let originY = Double(boundingBox.origin.y)
        let width = Double(boundingBox.size.width)
        let height = Double(boundingBox.size.height)

        guard originX.isFinite, originY.isFinite, width.isFinite, height.isFinite else { return nil }
        guard width > 0, height > 0, confidence.isFinite, confidence > 0 else { return nil }

        // Bottom-left origin -> top-left origin.
        let topY = 1.0 - originY - height
        let clampedX = min(max(originX, 0.0), 1.0)
        let clampedY = min(max(topY, 0.0), 1.0)
        let clampedWidth = min(width, 1.0 - clampedX)
        let clampedHeight = min(height, 1.0 - clampedY)
        guard clampedWidth > 0, clampedHeight > 0 else { return nil }

        let rect = NLENormalizedRect(x: clampedX, y: clampedY, width: clampedWidth, height: clampedHeight)
        return FocusObservation(
            timeMicros: timeMicros,
            rect: rect,
            confidence: min(max(confidence, 0.0), 1.0),
            source: source
        )
    }
}

// MARK: - Planner internals

/// Weighted focus sample used internally by the planner.
private struct FocusSample {
    let time: Int64
    let x: Double
    let y: Double
    let weight: Double
}

/// Time-ordered group of focus samples that collapses into one focal center.
private struct FocusCluster {
    var firstTime: Int64
    var lastTime: Int64
    var weightedX: Double
    var weightedY: Double
    var weight: Double
    var count: Int

    init(sample: FocusSample) {
        self.firstTime = sample.time
        self.lastTime = sample.time
        self.weightedX = sample.x * sample.weight
        self.weightedY = sample.y * sample.weight
        self.weight = sample.weight
        self.count = 1
    }

    var centerX: Double { weight > 0 ? weightedX / weight : 0.5 }
    var centerY: Double { weight > 0 ? weightedY / weight : 0.5 }

    mutating func absorb(_ sample: FocusSample) {
        firstTime = min(firstTime, sample.time)
        lastTime = max(lastTime, sample.time)
        weightedX += sample.x * sample.weight
        weightedY += sample.y * sample.weight
        weight += sample.weight
        count += 1
    }
}

// MARK: - Path planner

/// Builds and samples deterministic camera paths from focus observations.
public struct ChoreoPathPlanner: Sendable {
    private static let minimumConfidence: Double = 0.25
    private static let maximumArea: Double = 0.65
    private static let clusterGapMicros: Int64 = 1_500_000
    private static let deadzone: Double = 0.03
    private static let fullScreen = (x: 0.5, y: 0.5, zoom: 1.0)

    public init() {}

    // MARK: Plan

    public func plan(
        clipId: String,
        trackId: String,
        durationMicros: I64Micros,
        observations: [FocusObservation],
        style: ChoreoStyle,
        amplitude: ChoreoAmplitude
    ) -> ChoreoPlan {
        let duration = max(durationMicros.rawValue, 0)
        let opening = Self.fullScreenKeyframe(timeMicros: 0)

        guard duration > 0 else {
            return ChoreoPlan(
                clipId: clipId,
                trackId: trackId,
                style: style,
                amplitude: amplitude,
                keyframes: [opening],
                focusCount: 0
            )
        }

        let samples = observations
            .compactMap { Self.makeSample(from: $0, duration: duration) }
            .sorted(by: Self.sampleOrder)

        let clusters = Self.clusterize(samples)
        let zoom = Self.targetZoom(style: style, amplitude: amplitude)

        var keyframes: [CameraKeyframe] = [opening]
        var lastFocusTime: Int64 = 0
        var lastFocusCenter: (x: Double, y: Double)?

        for cluster in clusters {
            let centerX = cluster.centerX
            let centerY = cluster.centerY

            if let previous = lastFocusCenter {
                let dx = centerX - previous.x
                let dy = centerY - previous.y
                if (dx * dx + dy * dy).squareRoot() < Self.deadzone { continue }
            }

            let time = min(max(cluster.firstTime, 1), duration - 1)
            guard time > lastFocusTime, time < duration else { continue }

            let clamped = Self.clampCenter(x: centerX, y: centerY, zoom: zoom)
            keyframes.append(
                CameraKeyframe(
                    timeMicros: I64Micros(time),
                    centerX: clamped.x,
                    centerY: clamped.y,
                    zoom: zoom,
                    curve: ChoreoCurve.smooth
                )
            )
            lastFocusTime = time
            lastFocusCenter = (centerX, centerY)
        }

        keyframes.append(Self.fullScreenKeyframe(timeMicros: duration))

        return ChoreoPlan(
            clipId: clipId,
            trackId: trackId,
            style: style,
            amplitude: amplitude,
            keyframes: keyframes,
            focusCount: max(keyframes.count - 2, 0)
        )
    }

    // MARK: Sample

    public func sample(plan: ChoreoPlan, at timeMicros: I64Micros) -> CameraKeyframe {
        let keyframes = plan.keyframes
        guard let first = keyframes.first else {
            return Self.fullScreenKeyframe(timeMicros: timeMicros.rawValue, curve: ChoreoCurve.hold)
        }

        guard let last = keyframes.last, keyframes.count > 1 else {
            return CameraKeyframe(
                timeMicros: timeMicros,
                centerX: first.centerX,
                centerY: first.centerY,
                zoom: first.zoom,
                curve: first.curve
            )
        }

        if timeMicros <= first.timeMicros {
            return CameraKeyframe(
                timeMicros: timeMicros,
                centerX: first.centerX,
                centerY: first.centerY,
                zoom: first.zoom,
                curve: first.curve
            )
        }

        if timeMicros >= last.timeMicros {
            return CameraKeyframe(
                timeMicros: timeMicros,
                centerX: last.centerX,
                centerY: last.centerY,
                zoom: last.zoom,
                curve: last.curve
            )
        }

        var lower = first
        var upper = last
        for index in 1..<keyframes.count {
            if timeMicros <= keyframes[index].timeMicros {
                lower = keyframes[index - 1]
                upper = keyframes[index]
                break
            }
        }

        if lower.curve == ChoreoCurve.hold {
            return CameraKeyframe(
                timeMicros: timeMicros,
                centerX: lower.centerX,
                centerY: lower.centerY,
                zoom: lower.zoom,
                curve: lower.curve
            )
        }

        let span = Double(upper.timeMicros.rawValue - lower.timeMicros.rawValue)
        let rawProgress: Double
        if span <= 0 {
            rawProgress = 1.0
        } else {
            rawProgress = min(max(Double(timeMicros.rawValue - lower.timeMicros.rawValue) / span, 0.0), 1.0)
        }
        let eased = Self.smoothStep(rawProgress)

        let zoom = exp(Self.lerp(log(max(lower.zoom, 1.0)), log(max(upper.zoom, 1.0)), eased))
        let centerX = Self.lerp(lower.centerX, upper.centerX, eased)
        let centerY = Self.lerp(lower.centerY, upper.centerY, eased)
        let clamped = Self.clampCenter(x: centerX, y: centerY, zoom: zoom)

        return CameraKeyframe(
            timeMicros: timeMicros,
            centerX: clamped.x,
            centerY: clamped.y,
            zoom: zoom,
            curve: lower.curve
        )
    }

    // MARK: Sanitising

    private static func makeSample(from observation: FocusObservation, duration: Int64) -> FocusSample? {
        let rect = observation.rect
        guard observation.confidence.isFinite, observation.confidence >= minimumConfidence else { return nil }
        guard rect.x.isFinite, rect.y.isFinite, rect.width.isFinite, rect.height.isFinite else { return nil }
        guard rect.width > 0, rect.height > 0 else { return nil }
        guard rect.width * rect.height <= maximumArea else { return nil }

        let time = observation.timeMicros.rawValue
        guard time >= 0, time <= duration else { return nil }

        let weight = ChoreoFocusSource.weight(for: observation.source) * max(observation.confidence, 0.05)
        guard weight.isFinite, weight > 0 else { return nil }

        let centerX = min(max(rect.x + rect.width / 2, 0.0), 1.0)
        let centerY = min(max(rect.y + rect.height / 2, 0.0), 1.0)
        return FocusSample(time: time, x: centerX, y: centerY, weight: weight)
    }

    private static func sampleOrder(_ lhs: FocusSample, _ rhs: FocusSample) -> Bool {
        if lhs.time != rhs.time { return lhs.time < rhs.time }
        if lhs.weight != rhs.weight { return lhs.weight > rhs.weight }
        if lhs.x != rhs.x { return lhs.x < rhs.x }
        return lhs.y < rhs.y
    }

    // MARK: Clustering

    /// Consecutive observations less than `clusterGapMicros` apart collapse into
    /// one weighted focus cluster.
    private static func clusterize(_ samples: [FocusSample]) -> [FocusCluster] {
        var clusters: [FocusCluster] = []
        for sample in samples {
            if var tail = clusters.last, sample.time - tail.lastTime < clusterGapMicros {
                tail.absorb(sample)
                clusters[clusters.count - 1] = tail
            } else {
                clusters.append(FocusCluster(sample: sample))
            }
        }
        return clusters
    }

    // MARK: Geometry

    private static func targetZoom(style: ChoreoStyle, amplitude: ChoreoAmplitude) -> Double {
        let factor: Double
        switch style {
        case .push, .reveal, .spotlight: factor = 1.0
        case .slide: factor = 0.92
        case .drift: factor = 0.85
        case .overview: factor = 0.65
        }
        let zoom = 1.0 + (amplitude.maxZoom - 1.0) * factor
        return min(max(zoom, 1.0), amplitude.maxZoom)
    }

    /// Keeps the viewport fully inside the frame for any `(centerX, centerY, zoom)`.
    private static func clampCenter(x: Double, y: Double, zoom: Double) -> (x: Double, y: Double) {
        let safeZoom = zoom.isFinite ? max(zoom, 1.0) : 1.0
        let halfWidth = 0.5 / safeZoom
        let halfHeight = 0.5 / safeZoom
        let safeX = x.isFinite ? x : fullScreen.x
        let safeY = y.isFinite ? y : fullScreen.y
        return (
            x: min(max(safeX, halfWidth), 1.0 - halfWidth),
            y: min(max(safeY, halfHeight), 1.0 - halfHeight)
        )
    }

    private static func fullScreenKeyframe(
        timeMicros: Int64,
        curve: String = ChoreoCurve.smooth
    ) -> CameraKeyframe {
        CameraKeyframe(
            timeMicros: I64Micros(timeMicros),
            centerX: fullScreen.x,
            centerY: fullScreen.y,
            zoom: fullScreen.zoom,
            curve: curve
        )
    }

    // MARK: Interpolation math

    /// Quintic smooth step `6p^5 - 15p^4 + 10p^3`.
    private static func smoothStep(_ progress: Double) -> Double {
        let p3 = progress * progress * progress
        let p4 = p3 * progress
        let p5 = p4 * progress
        return min(max(6.0 * p5 - 15.0 * p4 + 10.0 * p3, 0.0), 1.0)
    }

    private static func lerp(_ start: Double, _ end: Double, _ t: Double) -> Double {
        start + (end - start) * t
    }
}

// MARK: - Command compiler

/// Serialises a `ChoreoPlan` into a deterministic `updateClip` editor command.
public struct ChoreoCommandCompiler: Sendable {
    public init() {}

    public func compile(plan: ChoreoPlan, expectedRevision: UInt64) -> EditorCommand {
        EditorCommand.updateClip(
            expectedRevision: expectedRevision,
            trackId: plan.trackId,
            clipId: plan.clipId,
            patch: ["choreoPlan": Self.jsonPayload(for: plan)],
            commandId: Self.commandId(for: plan, expectedRevision: expectedRevision)
        )
    }

    private static func commandId(for plan: ChoreoPlan, expectedRevision: UInt64) -> String {
        "choreo-\(plan.clipId)-\(plan.style.rawValue)-\(plan.amplitude.rawValue)-r\(expectedRevision)"
    }

    private static func jsonPayload(for plan: ChoreoPlan) -> JSONValue {
        .object([
            "clipId": .string(plan.clipId),
            "trackId": .string(plan.trackId),
            "style": .string(plan.style.rawValue),
            "amplitude": .string(plan.amplitude.rawValue),
            "focusCount": .int(Int64(plan.focusCount)),
            "keyframes": .array(plan.keyframes.map { keyframe in
                .object([
                    "timeMicros": .string(keyframe.timeMicros.description),
                    "centerX": .double(keyframe.centerX),
                    "centerY": .double(keyframe.centerY),
                    "zoom": .double(keyframe.zoom),
                    "curve": .string(keyframe.curve)
                ])
            })
        ])
    }
}
