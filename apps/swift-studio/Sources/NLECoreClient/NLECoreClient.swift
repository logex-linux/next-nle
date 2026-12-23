//  NLECoreClient.swift
//  NLECoreClient
//
//  Swift 6 (.v6) / macOS 14+
//  Zero `@unchecked Sendable`, zero warning suppression.

import Darwin
import Foundation

// MARK: - I64Micros

/// Canonical microsecond timestamp. Serializes as a canonical decimal string so that
/// JSON round-trips never lose precision and never accept sloppy input.
public struct I64Micros: Hashable, Comparable, Codable, Sendable, CustomStringConvertible {
    public let rawValue: Int64

    public init(_ rawValue: Int64) {
        self.rawValue = rawValue
    }

    public init(seconds: Double) {
        let scaled = (seconds * 1_000_000).rounded()
        if scaled.isFinite {
            let clamped = min(max(scaled, Double(Int64.min)), Double(Int64.max))
            self.rawValue = Int64(clamped)
        } else {
            self.rawValue = 0
        }
    }

    public var seconds: Double {
        Double(rawValue) / 1_000_000
    }

    public static let zero = I64Micros(0)

    public static func < (lhs: I64Micros, rhs: I64Micros) -> Bool {
        lhs.rawValue < rhs.rawValue
    }

    public var description: String {
        String(rawValue)
    }

    // MARK: Codable

    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()
        let text = try container.decode(String.self)
        guard let parsed = I64Micros.parseCanonicalDecimal(text) else {
            throw DecodingError.dataCorruptedError(
                in: container,
                debugDescription: "Invalid canonical microsecond string: \(text)"
            )
        }
        self.rawValue = parsed
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        try container.encode(String(rawValue))
    }

    /// Accepts only canonical decimal integers: optional `-`, then digits,
    /// no leading zeros (except `0` itself), no `-0`, no `+`, no whitespace.
    private static func parseCanonicalDecimal(_ text: String) -> Int64? {
        guard !text.isEmpty else { return nil }

        var body = text
        var isNegative = false
        if body.hasPrefix("-") {
            isNegative = true
            body.removeFirst()
        }

        guard !body.isEmpty else { return nil }
        guard body.allSatisfy({ $0.isASCII && $0.isNumber }) else { return nil }

        if body.count > 1 && body.hasPrefix("0") { return nil }
        if isNegative && body == "0" { return nil }

        return Int64(isNegative ? "-\(body)" : body)
    }
}

// MARK: - JSONValue

public enum JSONValue: Equatable, Hashable, Codable, Sendable {
    case null
    case bool(Bool)
    case int(Int64)
    case double(Double)
    case string(String)
    case array([JSONValue])
    case object([String: JSONValue])

    public init(from decoder: any Decoder) throws {
        let container = try decoder.singleValueContainer()

        if container.decodeNil() {
            self = .null
            return
        }
        if let boolValue = try? container.decode(Bool.self) {
            self = .bool(boolValue)
            return
        }
        if let intValue = try? container.decode(Int64.self) {
            self = .int(intValue)
            return
        }
        if let doubleValue = try? container.decode(Double.self) {
            self = .double(doubleValue)
            return
        }
        if let stringValue = try? container.decode(String.self) {
            self = .string(stringValue)
            return
        }
        if let arrayValue = try? container.decode([JSONValue].self) {
            self = .array(arrayValue)
            return
        }
        if let objectValue = try? container.decode([String: JSONValue].self) {
            self = .object(objectValue)
            return
        }
        throw DecodingError.dataCorruptedError(
            in: container,
            debugDescription: "Unsupported JSON value"
        )
    }

    public func encode(to encoder: any Encoder) throws {
        var container = encoder.singleValueContainer()
        switch self {
        case .null:
            try container.encodeNil()
        case .bool(let value):
            try container.encode(value)
        case .int(let value):
            try container.encode(value)
        case .double(let value):
            try container.encode(value)
        case .string(let value):
            try container.encode(value)
        case .array(let value):
            try container.encode(value)
        case .object(let value):
            try container.encode(value)
        }
    }

    // MARK: Convenience accessors

    public var stringValue: String? {
        if case .string(let value) = self { return value }
        return nil
    }

    public var intValue: Int64? {
        if case .int(let value) = self { return value }
        return nil
    }

    public var doubleValue: Double? {
        switch self {
        case .double(let value): return value
        case .int(let value): return Double(value)
        default: return nil
        }
    }

    public var arrayValue: [JSONValue]? {
        if case .array(let value) = self { return value }
        return nil
    }

    public var objectValue: [String: JSONValue]? {
        if case .object(let value) = self { return value }
        return nil
    }
}

// MARK: - Geometry / timing primitives

public typealias NLENormalizedRect = NormalizedRect

public struct NormalizedRect: Equatable, Hashable, Codable, Sendable {
    public let x: Double
    public let y: Double
    public let width: Double
    public let height: Double

    public init(x: Double, y: Double, width: Double, height: Double) {
        self.x = x
        self.y = y
        self.width = width
        self.height = height
    }
}

public struct Rational: Equatable, Hashable, Codable, Sendable {
    public let num: Int
    public let den: Int

    public init(num: Int, den: Int) {
        self.num = num
        self.den = den
    }
}

// MARK: - Timeline summaries

public struct ClipSummary: Identifiable, Equatable, Hashable, Codable, Sendable {
    public let id: String
    public let trackId: String
    public let name: String
    public let kind: String
    public let startMicros: I64Micros
    public let durationMicros: I64Micros
    public let depthLayer: String?

    public init(
        id: String,
        trackId: String,
        name: String,
        kind: String,
        startMicros: I64Micros,
        durationMicros: I64Micros,
        depthLayer: String? = nil
    ) {
        self.id = id
        self.trackId = trackId
        self.name = name
        self.kind = kind
        self.startMicros = startMicros
        self.durationMicros = durationMicros
        self.depthLayer = depthLayer
    }
}

public struct TrackSummary: Identifiable, Equatable, Hashable, Codable, Sendable {
    public let id: String
    public let name: String
    public let kind: String
    public let clips: [ClipSummary]

    public init(id: String, name: String, kind: String, clips: [ClipSummary]) {
        self.id = id
        self.name = name
        self.kind = kind
        self.clips = clips
    }
}

// MARK: - Specs

public struct ColorGradeSpec: Equatable, Hashable, Codable, Sendable {
    public let enabled: Bool
    public let preset: String
    public let temperature: Double
    public let tint: Double
    public let exposure: Double
    public let contrast: Double
    public let saturation: Double
    public let highlights: Double
    public let shadows: Double
    public let fade: Double
    public let vignette: Double
    public let grain: Double

    public init(
        enabled: Bool,
        preset: String,
        temperature: Double,
        tint: Double,
        exposure: Double,
        contrast: Double,
        saturation: Double,
        highlights: Double,
        shadows: Double,
        fade: Double,
        vignette: Double,
        grain: Double
    ) {
        self.enabled = enabled
        self.preset = preset
        self.temperature = temperature
        self.tint = tint
        self.exposure = exposure
        self.contrast = contrast
        self.saturation = saturation
        self.highlights = highlights
        self.shadows = shadows
        self.fade = fade
        self.vignette = vignette
        self.grain = grain
    }

    public static let neutral = ColorGradeSpec(
        enabled: false,
        preset: "clean_editorial",
        temperature: 0,
        tint: 0,
        exposure: 0,
        contrast: 0,
        saturation: 0,
        highlights: 0,
        shadows: 0,
        fade: 0,
        vignette: 0,
        grain: 0
    )
}

public struct MotionBlurSpec: Equatable, Hashable, Codable, Sendable {
    public let enabled: Bool
    public let samples: Int
    public let shutterAngle: Double

    public init(enabled: Bool, samples: Int, shutterAngle: Double) {
        self.enabled = enabled
        self.samples = samples
        self.shutterAngle = shutterAngle
    }
}

public struct WebSceneRef: Equatable, Hashable, Codable, Sendable {
    public let path: String
    public let graphics: String
    public let motionBlur: MotionBlurSpec?

    public init(path: String, graphics: String, motionBlur: MotionBlurSpec? = nil) {
        self.path = path
        self.graphics = graphics
        self.motionBlur = motionBlur
    }
}

// MARK: - ProjectSnapshot

public struct ProjectSnapshot: Equatable, Codable, Sendable {
    public let schemaVersion: String
    public let id: String
    public let name: String
    public let revision: UInt64
    public let tracks: [TrackSummary]
    public let colorGrade: ColorGradeSpec?
    public let raw: JSONValue

    public init(
        schemaVersion: String,
        id: String,
        name: String,
        revision: UInt64,
        tracks: [TrackSummary],
        colorGrade: ColorGradeSpec? = nil,
        raw: JSONValue = .null
    ) {
        self.schemaVersion = schemaVersion
        self.id = id
        self.name = name
        self.revision = revision
        self.tracks = tracks
        self.colorGrade = colorGrade
        self.raw = raw
    }

    public init(from decoder: any Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        self.schemaVersion = try container.decode(String.self, forKey: .schemaVersion)
        self.id = try container.decode(String.self, forKey: .id)
        self.name = try container.decode(String.self, forKey: .name)
        self.revision = try container.decode(UInt64.self, forKey: .revision)
        self.tracks = (try? container.decode([TrackSummary].self, forKey: .tracks)) ?? []
        self.colorGrade = try container.decodeIfPresent(ColorGradeSpec.self, forKey: .colorGrade)
        self.raw = (try? container.decodeIfPresent(JSONValue.self, forKey: .raw)) ?? .object([:])
    }

    public static func sampleDemo() -> ProjectSnapshot {
        let intro = ClipSummary(
            id: "clip-1",
            trackId: "track-v1",
            name: "intro.mov",
            kind: "footage",
            startMicros: I64Micros(0),
            durationMicros: I64Micros(seconds: 4.5),
            depthLayer: "above_subject"
        )
        let bRoll = ClipSummary(
            id: "clip-2",
            trackId: "track-v1",
            name: "b-roll.mov",
            kind: "footage",
            startMicros: I64Micros(seconds: 4.5),
            durationMicros: I64Micros(seconds: 6),
            depthLayer: nil
        )
        let music = ClipSummary(
            id: "clip-3",
            trackId: "track-a1",
            name: "music.wav",
            kind: "audio",
            startMicros: I64Micros(0),
            durationMicros: I64Micros(seconds: 10.5),
            depthLayer: nil
        )
        let tracks = [
            TrackSummary(id: "track-v1", name: "V1", kind: "video", clips: [intro, bRoll]),
            TrackSummary(id: "track-a1", name: "A1", kind: "audio", clips: [music])
        ]
        return ProjectSnapshot(
            schemaVersion: "1.3.0",
            id: "demo-project",
            name: "Demo Project",
            revision: 1,
            tracks: tracks,
            colorGrade: .neutral,
            raw: .object([
                "schemaVersion": .string("1.3.0"),
                "id": .string("demo-project"),
                "revision": .int(1),
                "scene": .object([
                    "path": .string("scenes/demo.html"),
                    "graphics": .string("webgl")
                ])
            ])
        )
    }
}

// MARK: - EditorCommand

public struct EditorCommand: Equatable, Codable, Sendable {
    public let commandId: String
    public let expectedRevision: UInt64
    public let body: [String: JSONValue]

    public init(commandId: String, expectedRevision: UInt64, body: [String: JSONValue]) {
        self.commandId = commandId
        self.expectedRevision = expectedRevision
        self.body = body
    }

    public var commandType: String? {
        if case .string(let value)? = body["type"] {
            return value
        }
        return nil
    }

    /// Transaction envelope wrapping sub-command bodies (`transaction.apply` + `all_or_nothing`).
    public static func transaction(
        expectedRevision: UInt64,
        commands: [EditorCommand],
        commandId: String = UUID().uuidString
    ) -> EditorCommand {
        EditorCommand(
            commandId: commandId,
            expectedRevision: expectedRevision,
            body: [
                "type": .string("transaction.apply"),
                "mode": .string("all_or_nothing"),
                "commands": .array(commands.map { .object($0.body) })
            ]
        )
    }

    public static func updateClip(
        expectedRevision: UInt64,
        trackId: String,
        clipId: String,
        patch: [String: JSONValue],
        commandId: String = UUID().uuidString
    ) -> EditorCommand {
        _ = trackId
        return EditorCommand(
            commandId: commandId,
            expectedRevision: expectedRevision,
            body: [
                "type": .string("timeline.update_clip"),
                "clipId": .string(clipId),
                "patch": .object(patch)
            ]
        )
    }

    public static func rippleRemove(
        expectedRevision: UInt64,
        trackId: String,
        startMicros: I64Micros,
        endMicros: I64Micros,
        commandId: String = UUID().uuidString
    ) -> EditorCommand {
        EditorCommand(
            commandId: commandId,
            expectedRevision: expectedRevision,
            body: [
                "type": .string("timeline.ripple_remove"),
                "trackId": .string(trackId),
                "startMicros": .string(startMicros.description),
                "endMicros": .string(endMicros.description)
            ]
        )
    }

    public static func setColorGrade(
        expectedRevision: UInt64,
        spec: ColorGradeSpec,
        commandId: String = UUID().uuidString
    ) -> EditorCommand {
        EditorCommand(
            commandId: commandId,
            expectedRevision: expectedRevision,
            body: [
                "type": .string("timeline.set_color_grade"),
                "colorGrade": spec.jsonValue
            ]
        )
    }

    public static func insertClip(
        expectedRevision: UInt64,
        trackId: String,
        clip: ClipSummary,
        commandId: String = UUID().uuidString
    ) -> EditorCommand {
        EditorCommand(
            commandId: commandId,
            expectedRevision: expectedRevision,
            body: [
                "type": .string("timeline.insert_clip"),
                "trackId": .string(trackId),
                "clip": clip.jsonValue
            ]
        )
    }
}

extension EditorCommand {
    /// Wire representation matching `command.schema.json` (`expectedRevision` is integer).
    var jsonValue: JSONValue {
        .object([
            "commandId": .string(commandId),
            "expectedRevision": .int(Int64(expectedRevision)),
            "body": .object(body)
        ])
    }
}

extension ClipSummary {
    var jsonValue: JSONValue {
        var object: [String: JSONValue] = [
            "id": .string(id),
            "trackId": .string(trackId),
            "name": .string(name),
            "kind": .string(kind),
            "startMicros": .string(startMicros.description),
            "durationMicros": .string(durationMicros.description)
        ]
        if let depthLayer {
            object["depthLayer"] = .string(depthLayer)
        }
        return .object(object)
    }
}

extension ColorGradeSpec {
    var jsonValue: JSONValue {
        .object([
            "enabled": .bool(enabled),
            "preset": .string(preset),
            "temperature": .double(temperature),
            "tint": .double(tint),
            "exposure": .double(exposure),
            "contrast": .double(contrast),
            "saturation": .double(saturation),
            "highlights": .double(highlights),
            "shadows": .double(shadows),
            "fade": .double(fade),
            "vignette": .double(vignette),
            "grain": .double(grain)
        ])
    }
}

// MARK: - Errors

public enum NLECoreClientError: Error, Equatable, LocalizedError, Sendable {
    case revisionConflict(expected: UInt64, actual: UInt64)
    case turnUndoConflict(expected: UInt64, actual: UInt64)
    case turnUndoExpired
    case turnAlreadyUndone
    case rpcError(code: Int, message: String)
    case transportClosed
    case invalidFrame
    case daemonStartupFailed(String)

    public var errorDescription: String? {
        switch self {
        case .revisionConflict(let expected, let actual):
            return "Revision conflict: expected \(expected), actual \(actual)"
        case .turnUndoConflict(let expected, let actual):
            return "Turn undo conflict: expected \(expected), actual \(actual)"
        case .turnUndoExpired:
            return "Turn undo session expired"
        case .turnAlreadyUndone:
            return "Turn already undone"
        case .rpcError(let code, let message):
            return "RPC error \(code): \(message)"
        case .transportClosed:
            return "Transport closed"
        case .invalidFrame:
            return "Invalid frame"
        case .daemonStartupFailed(let detail):
            return "Daemon startup failed: \(detail)"
        }
    }
}

// MARK: - TurnUndoGuard

public struct TurnUndoGuard: Equatable, Codable, Sendable {
    public let turnStartRevision: UInt64
    public let turnEndRevision: UInt64
    public let sessionExpired: Bool
    public let undone: Bool

    public init(
        turnStartRevision: UInt64,
        turnEndRevision: UInt64,
        sessionExpired: Bool,
        undone: Bool
    ) {
        self.turnStartRevision = turnStartRevision
        self.turnEndRevision = turnEndRevision
        self.sessionExpired = sessionExpired
        self.undone = undone
    }

    public func validate(currentRevision: UInt64) throws {
        if sessionExpired {
            throw NLECoreClientError.turnUndoExpired
        }
        if undone {
            throw NLECoreClientError.turnAlreadyUndone
        }
        guard currentRevision == turnEndRevision else {
            throw NLECoreClientError.turnUndoConflict(
                expected: turnEndRevision,
                actual: currentRevision
            )
        }
    }
}

// MARK: - FrameCodec

public struct FrameCodec: Sendable {
    /// 16 MiB hard upper bound for a single framed payload.
    public static let maxFrameSize: UInt32 = 16 * 1024 * 1024

    public init() {}

    /// Prefixes `payload` with a 4-byte big-endian length header.
    public func encodeFrame(_ payload: Data) throws -> Data {
        guard payload.count <= Int(FrameCodec.maxFrameSize) else {
            throw NLECoreClientError.invalidFrame
        }
        let length = UInt32(payload.count)
        var frame = Data(capacity: payload.count + 4)
        frame.append(UInt8((length >> 24) & 0xFF))
        frame.append(UInt8((length >> 16) & 0xFF))
        frame.append(UInt8((length >> 8) & 0xFF))
        frame.append(UInt8(length & 0xFF))
        frame.append(payload)
        return frame
    }

    /// Reads the 4-byte big-endian length header and rejects oversized frames.
    public func decodeFrameHeader(_ header: Data) throws -> UInt32 {
        guard header.count >= 4 else {
            throw NLECoreClientError.invalidFrame
        }
        var length: UInt32 = 0
        for byte in header.prefix(4) {
            length = (length << 8) | UInt32(byte)
        }
        guard length <= FrameCodec.maxFrameSize else {
            throw NLECoreClientError.invalidFrame
        }
        return length
    }
}

// MARK: - Transport protocol

public protocol NLETransport: Sendable {
    func send(
        method: String,
        params: [String: JSONValue],
        contractVersion: String
    ) async throws -> JSONValue

    func close() async
}

// MARK: - UnixSocketTransport

/// POSIX `AF_UNIX` / `SOCK_STREAM` transport speaking length-prefixed JSON-RPC 2.0.
public actor UnixSocketTransport: NLETransport {
    private let socketPath: String
    private let codec: FrameCodec
    private var socketFD: Int32 = -1
    private var requestCounter: UInt64 = 0

    public init(socketPath: String, codec: FrameCodec = FrameCodec()) {
        self.socketPath = socketPath
        self.codec = codec
    }

    public init(socketURL: URL, codec: FrameCodec = FrameCodec()) {
        self.socketPath = socketURL.path
        self.codec = codec
    }

    deinit {
        if socketFD >= 0 {
            _ = Darwin.close(socketFD)
        }
    }

    public func send(
        method: String,
        params: [String: JSONValue],
        contractVersion: String
    ) async throws -> JSONValue {
        let handle = try ensureConnected()
        requestCounter &+= 1
        let request: JSONValue = .object([
            "jsonrpc": .string("2.0"),
            "id": .string("req-\(requestCounter)"),
            "method": .string(method),
            "params": .object(params),
            "contractVersion": .string(contractVersion)
        ])

        let payload = try JSONEncoder().encode(request)
        let frame = try codec.encodeFrame(payload)

        do {
            try writeAll(frame, to: handle)
            let header = try readExactly(4, from: handle)
            let length = try codec.decodeFrameHeader(header)
            let body = try readExactly(Int(length), from: handle)
            let response = try JSONDecoder().decode(JSONValue.self, from: body)
            return try Self.parseResponse(response)
        } catch {
            closeSocket()
            throw error
        }
    }

    public func close() async {
        closeSocket()
    }

    // MARK: Socket lifecycle

    private func closeSocket() {
        if socketFD >= 0 {
            _ = Darwin.close(socketFD)
            socketFD = -1
        }
    }

    private func ensureConnected() throws -> Int32 {
        if socketFD >= 0 {
            return socketFD
        }

        let handle = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard handle >= 0 else {
            throw NLECoreClientError.rpcError(
                code: Int(errno),
                message: "socket() failed"
            )
        }

        var noSigPipe: Int32 = 1
        _ = Darwin.setsockopt(
            handle,
            SOL_SOCKET,
            SO_NOSIGPIPE,
            &noSigPipe,
            socklen_t(MemoryLayout<Int32>.size)
        )
        var timeout = timeval(tv_sec: 30, tv_usec: 0)
        _ = Darwin.setsockopt(
            handle,
            SOL_SOCKET,
            SO_RCVTIMEO,
            &timeout,
            socklen_t(MemoryLayout<timeval>.size)
        )
        _ = Darwin.setsockopt(
            handle,
            SOL_SOCKET,
            SO_SNDTIMEO,
            &timeout,
            socklen_t(MemoryLayout<timeval>.size)
        )

        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)
        address.sun_len = UInt8(MemoryLayout<sockaddr_un>.size)

        let pathBytes = Array(socketPath.utf8)
        let pathCapacity = MemoryLayout.size(ofValue: address.sun_path)
        guard pathBytes.count < pathCapacity else {
            _ = Darwin.close(handle)
            throw NLECoreClientError.daemonStartupFailed("Socket path too long: \(socketPath)")
        }
        withUnsafeMutableBytes(of: &address.sun_path) { destination in
            for (index, byte) in pathBytes.enumerated() {
                destination[index] = byte
            }
            destination[pathBytes.count] = 0
        }

        let result = withUnsafePointer(to: &address) { pointer -> Int32 in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) { socketPointer in
                Darwin.connect(handle, socketPointer, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }
        guard result == 0 else {
            let code = Int(errno)
            _ = Darwin.close(handle)
            throw NLECoreClientError.rpcError(
                code: code,
                message: "connect(\(socketPath)) failed"
            )
        }

        socketFD = handle
        return handle
    }

    // MARK: Blocking IO helpers

    private func writeAll(_ data: Data, to handle: Int32) throws {
        let total = data.count
        guard total > 0 else { return }
        var offset = 0
        try data.withUnsafeBytes { raw in
            guard let base = raw.bindMemory(to: UInt8.self).baseAddress else {
                throw NLECoreClientError.invalidFrame
            }
            while offset < total {
                let written = Darwin.write(handle, base + offset, total - offset)
                if written > 0 {
                    offset += written
                    continue
                }
                if written < 0 && errno == EINTR {
                    continue
                }
                throw NLECoreClientError.transportClosed
            }
        }
    }

    private func readExactly(_ count: Int, from handle: Int32) throws -> Data {
        guard count > 0 else { return Data() }
        var buffer = Data(count: count)
        var received = 0
        try buffer.withUnsafeMutableBytes { raw in
            guard let base = raw.bindMemory(to: UInt8.self).baseAddress else {
                throw NLECoreClientError.invalidFrame
            }
            while received < count {
                let readCount = Darwin.read(handle, base + received, count - received)
                if readCount > 0 {
                    received += readCount
                    continue
                }
                if readCount == 0 {
                    throw NLECoreClientError.transportClosed
                }
                if errno == EINTR {
                    continue
                }
                throw NLECoreClientError.transportClosed
            }
        }
        return buffer
    }

    // MARK: Envelope parsing

    private static func parseResponse(_ response: JSONValue) throws -> JSONValue {
        guard case .object(let object) = response else {
            throw NLECoreClientError.invalidFrame
        }
        if let failure = object["error"], case .object(let detail) = failure {
            if let commandError = detail["data"]?.objectValue?["commandError"]?.objectValue,
               commandError["code"]?.stringValue == "REVISION_CONFLICT" {
                let expected = UInt64(commandError["expectedRevision"]?.intValue ?? 0)
                let actual = UInt64(commandError["actualRevision"]?.intValue ?? 0)
                throw NLECoreClientError.revisionConflict(expected: expected, actual: actual)
            }
            let code = Int(detail["code"]?.intValue ?? -1)
            let message = detail["message"]?.stringValue ?? "unknown error"
            throw NLECoreClientError.rpcError(code: code, message: message)
        }
        if let result = object["result"] {
            return result
        }
        throw NLECoreClientError.invalidFrame
    }
}

// MARK: - DaemonProcessManager

/// Launches the local core daemon and resolves the socket path it reports
/// on the first stdout line (`STARTING` JSON handshake).
public actor DaemonProcessManager {
    public let daemonURL: URL
    public let projectRoot: URL
    public let socketURL: URL
    public let toolset: String
    public let contractVersion: String

    private var process: Process?
    private var stdoutPipe: Pipe?

    public init(
        daemonURL: URL,
        projectRoot: URL,
        socketURL: URL? = nil,
        toolset: String = "full",
        contractVersion: String = "1.3.0"
    ) {
        self.daemonURL = daemonURL
        self.projectRoot = projectRoot
        if let socketURL {
            self.socketURL = socketURL
        } else {
            // Keep Unix domain socket path well below macOS SUN_LEN (104 bytes).
            let shortId = String(UUID().uuidString.prefix(8)).lowercased()
            self.socketURL = URL(fileURLWithPath: "/tmp/nle-\(shortId)/d.sock")
        }
        self.toolset = toolset
        self.contractVersion = contractVersion
    }

    deinit {
        if let running = process, running.isRunning {
            running.terminate()
        }
    }

    /// Starts the daemon (idempotent while running) and returns the resolved socket URL.
    public func start() async throws -> URL {
        if let existing = process, existing.isRunning {
            return socketURL
        }

        let fileManager = FileManager.default
        let socketDirectory = socketURL.deletingLastPathComponent()
        try? fileManager.createDirectory(
            at: socketDirectory,
            withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700]
        )
        try? fileManager.setAttributes(
            [.posixPermissions: 0o700],
            ofItemAtPath: socketDirectory.path
        )
        if fileManager.fileExists(atPath: socketURL.path) {
            try? fileManager.removeItem(at: socketURL)
        }

        let pipe = Pipe()
        let launched = Process()
        launched.executableURL = daemonURL
        launched.arguments = [
            "--project-root", projectRoot.path,
            "--socket", socketURL.path,
            "--toolset", toolset,
            "--contract-version", contractVersion
        ]
        launched.standardOutput = pipe
        launched.standardError = FileHandle.standardError

        do {
            try launched.run()
        } catch {
            throw NLECoreClientError.daemonStartupFailed(
                "Failed to launch \(daemonURL.path): \(error.localizedDescription)"
            )
        }

        process = launched
        stdoutPipe = pipe

        let line: String
        do {
            line = try await readStartupLine(from: pipe.fileHandleForReading)
        } catch {
            await stop()
            throw error
        }

        // Drain any further stdout so the child never blocks on a full pipe.
        pipe.fileHandleForReading.readabilityHandler = { handle in
            _ = try? handle.read(upToCount: 64 * 1024)
        }

        let payload: JSONValue
        do {
            payload = try JSONDecoder().decode(JSONValue.self, from: Data(line.utf8))
        } catch {
            await stop()
            throw NLECoreClientError.daemonStartupFailed(
                "Unparseable startup handshake: \(line)"
            )
        }

        guard case .object(let object) = payload else {
            await stop()
            throw NLECoreClientError.daemonStartupFailed(
                "Startup handshake is not a JSON object: \(line)"
            )
        }

        let reported = object["endpoint"]?.stringValue
            ?? object["socket"]?.stringValue
            ?? object["socketPath"]?.stringValue
            ?? object["socketURL"]?.stringValue

        let resolvedURL: URL
        if let reported, !reported.isEmpty {
            resolvedURL = URL(fileURLWithPath: reported)
        } else {
            resolvedURL = socketURL
        }

        // Wait briefly for the listener socket file to appear after STARTING is emitted.
        let waitDeadline = Date().addingTimeInterval(2.0)
        while !fileManager.fileExists(atPath: resolvedURL.path) && Date() < waitDeadline {
            if !launched.isRunning {
                await stop()
                throw NLECoreClientError.daemonStartupFailed(
                    "Daemon exited before binding socket \(resolvedURL.path)"
                )
            }
            try? await Task.sleep(for: .milliseconds(25))
        }

        guard fileManager.fileExists(atPath: resolvedURL.path) else {
            await stop()
            throw NLECoreClientError.daemonStartupFailed(
                "Timed out waiting for daemon socket \(resolvedURL.path)"
            )
        }

        return resolvedURL
    }

    /// Sends SIGTERM, waits briefly, then escalates to SIGKILL.
    public func stop() async {
        guard let running = process else { return }

        if running.isRunning {
            running.terminate()
        }

        let deadline = Date().addingTimeInterval(2.0)
        while running.isRunning && Date() < deadline {
            try? await Task.sleep(for: .milliseconds(50))
        }

        if running.isRunning {
            _ = kill(running.processIdentifier, SIGKILL)
        }

        stdoutPipe?.fileHandleForReading.readabilityHandler = nil
        stdoutPipe = nil
        process = nil
    }

    private func readStartupLine(from handle: FileHandle) async throws -> String {
        let limit = 64 * 1024
        var bytes: [UInt8] = []
        do {
            for try await byte in handle.bytes {
                if byte == 0x0A { break }
                bytes.append(byte)
                if bytes.count > limit {
                    throw NLECoreClientError.daemonStartupFailed(
                        "Startup handshake line exceeded \(limit) bytes"
                    )
                }
            }
        } catch let error as NLECoreClientError {
            throw error
        } catch {
            throw NLECoreClientError.daemonStartupFailed(
                "Failed reading startup handshake: \(error.localizedDescription)"
            )
        }

        guard let line = String(bytes: bytes, encoding: .utf8) else {
            throw NLECoreClientError.daemonStartupFailed("Startup handshake is not valid UTF-8")
        }
        return line.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

// MARK: - NLECoreClient

public actor NLECoreClient {
    private let transport: any NLETransport
    public let contractVersion: String

    public init(transport: any NLETransport, contractVersion: String = "1.3.0") {
        self.transport = transport
        self.contractVersion = contractVersion
    }

    public func health() async throws -> JSONValue {
        try await transport.send(
            method: "core.health",
            params: [:],
            contractVersion: contractVersion
        )
    }

    public func openProject(locator: String) async throws -> ProjectSnapshot {
        let result = try await transport.send(
            method: "core.project.open",
            params: ["locator": .string(locator)],
            contractVersion: contractVersion
        )
        let projectPayload = result.objectValue?["project"] ?? result
        return try decodeResult(ProjectSnapshot.self, from: projectPayload)
    }

    public func openProject(rawProject: ProjectSnapshot) async throws -> ProjectSnapshot {
        let result = try await transport.send(
            method: "core.project.open",
            params: ["project": try encodeValue(rawProject)],
            contractVersion: contractVersion
        )
        let projectPayload = result.objectValue?["project"] ?? result
        return try decodeResult(ProjectSnapshot.self, from: projectPayload)
    }

    public func getProject() async throws -> ProjectSnapshot {
        let result = try await transport.send(
            method: "core.project.get",
            params: [:],
            contractVersion: contractVersion
        )
        let projectPayload = result.objectValue?["project"] ?? result
        return try decodeResult(ProjectSnapshot.self, from: projectPayload)
    }

    public func applyCommand(_ command: EditorCommand) async throws -> UInt64 {
        let result = try await transport.send(
            method: "core.command.apply",
            params: ["command": command.jsonValue],
            contractVersion: contractVersion
        )
        return try revision(from: result)
    }

    public func undo(expectedRevision: UInt64, commandId: String = UUID().uuidString) async throws -> UInt64 {
        let result = try await transport.send(
            method: "core.command.undo",
            params: [
                "expectedRevision": .int(Int64(expectedRevision)),
                "commandId": .string(commandId)
            ],
            contractVersion: contractVersion
        )
        return try revision(from: result)
    }

    public func redo(expectedRevision: UInt64, commandId: String = UUID().uuidString) async throws -> UInt64 {
        let result = try await transport.send(
            method: "core.command.redo",
            params: [
                "expectedRevision": .int(Int64(expectedRevision)),
                "commandId": .string(commandId)
            ],
            contractVersion: contractVersion
        )
        return try revision(from: result)
    }

    public func inspectTimeline(atMicros: I64Micros) async throws -> JSONValue {
        try await transport.send(
            method: "core.timeline.inspect",
            params: ["timeMicros": .string(atMicros.description)],
            contractVersion: contractVersion
        )
    }

    public func probeMedia(locator: String) async throws -> JSONValue {
        try await transport.send(
            method: "media.probe",
            params: ["locator": .string(locator)],
            contractVersion: contractVersion
        )
    }

    public func startExport(
        locator: String,
        startMicros: I64Micros,
        endMicros: I64Micros,
        profile: String,
        expectedRevision: UInt64 = 0
    ) async throws -> JSONValue {
        try await transport.send(
            method: "media.export.start",
            params: [
                "expectedRevision": .int(Int64(expectedRevision)),
                "exports": .array([
                    .object([
                        "locator": .string(locator),
                        "startMicros": .string(startMicros.description),
                        "endMicros": .string(endMicros.description),
                        "profile": .string(profile)
                    ])
                ])
            ],
            contractVersion: contractVersion
        )
    }

    public func close() async {
        await transport.close()
    }

    // MARK: Result decoding

    private func encodeValue<T: Encodable>(_ value: T) throws -> JSONValue {
        do {
            let data = try JSONEncoder().encode(value)
            return try JSONDecoder().decode(JSONValue.self, from: data)
        } catch {
            throw NLECoreClientError.invalidFrame
        }
    }

    private func decodeResult<T: Decodable>(_ type: T.Type, from value: JSONValue) throws -> T {
        do {
            let data = try JSONEncoder().encode(value)
            return try JSONDecoder().decode(type, from: data)
        } catch {
            throw NLECoreClientError.rpcError(
                code: -1,
                message: "Failed to decode \(T.self): \(error)"
            )
        }
    }

    private func revision(from value: JSONValue) throws -> UInt64 {
        switch value {
        case .int(let raw):
            guard raw >= 0 else { throw NLECoreClientError.invalidFrame }
            return UInt64(raw)
        case .string(let text):
            guard let parsed = UInt64(text) else { throw NLECoreClientError.invalidFrame }
            return parsed
        case .object(let object):
            if let failure = object["failure"], case .object(let detail) = failure,
               detail["kind"]?.stringValue == "revisionConflict" {
                let expected = UInt64(detail["expected"]?.intValue ?? 0)
                let actual = UInt64(detail["actual"]?.intValue ?? 0)
                throw NLECoreClientError.revisionConflict(expected: expected, actual: actual)
            }
            if let nested = object["revision"] {
                return try revision(from: nested)
            }
            if let nested = object["revisionAfter"] {
                return try revision(from: nested)
            }
            throw NLECoreClientError.invalidFrame
        default:
            throw NLECoreClientError.invalidFrame
        }
    }
}
