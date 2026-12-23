//  NLECoreClientTests.swift
//  NLECoreClientTests
//
//  Swift 6 (.v6) / macOS 14+

import XCTest
@testable import NLECoreClient

// MARK: - Test helpers

private func decodeJSON<T: Decodable>(_ type: T.Type, from json: String) throws -> T {
    try JSONDecoder().decode(type, from: Data(json.utf8))
}

private func encodeToJSONValue<T: Encodable>(_ value: T) throws -> JSONValue {
    let data = try JSONEncoder().encode(value)
    return try JSONDecoder().decode(JSONValue.self, from: data)
}

// MARK: - I64Micros

final class I64MicrosTests: XCTestCase {
    func testDecodesCanonicalDecimalStrings() throws {
        let cases: [(String, Int64)] = [
            ("0", 0),
            ("1", 1),
            ("-1", -1),
            ("1500000", 1_500_000),
            ("-9223372036854775808", Int64.min),
            ("9223372036854775807", Int64.max)
        ]
        for (text, expected) in cases {
            let decoded = try decodeJSON(I64Micros.self, from: "\"\(text)\"")
            XCTAssertEqual(decoded.rawValue, expected, "rawValue mismatch for \(text)")
            XCTAssertEqual(decoded.description, text)
        }
    }

    func testEncodesCanonicalDecimalString() throws {
        let data = try JSONEncoder().encode(I64Micros(1500))
        XCTAssertEqual(String(data: data, encoding: .utf8), "\"1500\"")

        let negative = try JSONEncoder().encode(I64Micros(-42))
        XCTAssertEqual(String(data: negative, encoding: .utf8), "\"-42\"")
    }

    func testDecodesLengthPrefixedValueFromStruct() throws {
        struct Box: Codable {
            let startMicros: I64Micros
        }
        let box = try decodeJSON(Box.self, from: "{\"startMicros\":\"2500000\"}")
        XCTAssertEqual(box.startMicros, I64Micros(2_500_000))
    }

    func testRejectsNonCanonicalStrings() {
        let invalid = [
            "\"01\"",
            "\"00\"",
            "\"-0\"",
            "\"+1\"",
            "\" 1\"",
            "\"1 \"",
            "\"1.0\"",
            "\"\"",
            "\"-\"",
            "\"abc\"",
            "\"0x10\"",
            "\"--1\"",
            "\"99999999999999999999999999\""
        ]
        for json in invalid {
            XCTAssertThrowsError(
                try decodeJSON(I64Micros.self, from: json),
                "expected rejection for \(json)"
            )
        }

        // Bare numbers and other JSON types are not canonical strings.
        XCTAssertThrowsError(try decodeJSON(I64Micros.self, from: "1500"))
        XCTAssertThrowsError(try decodeJSON(I64Micros.self, from: "null"))
        XCTAssertThrowsError(try decodeJSON(I64Micros.self, from: "true"))
    }

    func testSecondsAndOrdering() {
        XCTAssertEqual(I64Micros(seconds: 1.5).rawValue, 1_500_000)
        XCTAssertEqual(I64Micros(1_500_000).seconds, 1.5, accuracy: 1e-9)
        XCTAssertEqual(I64Micros.zero.rawValue, 0)
        XCTAssertTrue(I64Micros(1) < I64Micros(2))
        XCTAssertFalse(I64Micros(2) < I64Micros(2))
    }
}

// MARK: - JSONValue

final class JSONValueTests: XCTestCase {
    func testRoundTripAndAccessors() throws {
        let original: JSONValue = .object([
            "s": .string("text"),
            "i": .int(7),
            "d": .double(0.5),
            "b": .bool(true),
            "n": .null,
            "a": .array([.int(1), .string("two")])
        ])
        let data = try JSONEncoder().encode(original)
        let decoded = try JSONDecoder().decode(JSONValue.self, from: data)
        XCTAssertEqual(decoded, original)
        XCTAssertEqual(decoded.objectValue?["s"]?.stringValue, "text")
        XCTAssertEqual(decoded.objectValue?["i"]?.intValue, 7)
        XCTAssertEqual(decoded.objectValue?["d"]?.doubleValue, 0.5)
        XCTAssertEqual(decoded.objectValue?["a"]?.arrayValue?.count, 2)
        XCTAssertNil(decoded.objectValue?["s"]?.intValue)
        XCTAssertNil(decoded.arrayValue)
    }
}

// MARK: - EditorCommand

final class EditorCommandTests: XCTestCase {
    func testUpdateClipFactory() {
        let command = EditorCommand.updateClip(
            expectedRevision: 4,
            trackId: "track-v1",
            clipId: "clip-1",
            patch: ["name": .string("renamed.mov")],
            commandId: "cmd-1"
        )
        XCTAssertEqual(command.commandId, "cmd-1")
        XCTAssertEqual(command.expectedRevision, 4)
        XCTAssertEqual(command.commandType, "timeline.update_clip")
        XCTAssertNil(command.body["trackId"])
        XCTAssertEqual(command.body["clipId"], .string("clip-1"))
        XCTAssertEqual(command.body["patch"], .object(["name": .string("renamed.mov")]))
    }

    func testRippleRemoveFactory() {
        let command = EditorCommand.rippleRemove(
            expectedRevision: 2,
            trackId: "track-a1",
            startMicros: I64Micros(seconds: 1),
            endMicros: I64Micros(seconds: 2.5),
            commandId: "cmd-2"
        )
        XCTAssertEqual(command.commandType, "timeline.ripple_remove")
        XCTAssertEqual(command.body["startMicros"], .string("1000000"))
        XCTAssertEqual(command.body["endMicros"], .string("2500000"))
    }

    func testSetColorGradeFactory() {
        let command = EditorCommand.setColorGrade(
            expectedRevision: 3,
            spec: .neutral,
            commandId: "cmd-3"
        )
        XCTAssertEqual(command.commandType, "timeline.set_color_grade")
        XCTAssertEqual(command.body["colorGrade"]?.objectValue?["preset"], .string("clean_editorial"))
        XCTAssertEqual(command.body["colorGrade"]?.objectValue?["enabled"], .bool(false))
    }

    func testInsertClipFactory() {
        let clip = ClipSummary(
            id: "clip-9",
            trackId: "track-v1",
            name: "insert.mov",
            kind: "footage",
            startMicros: I64Micros(seconds: 3),
            durationMicros: I64Micros(seconds: 1.25),
            depthLayer: "behind_subject"
        )
        let command = EditorCommand.insertClip(
            expectedRevision: 5,
            trackId: "track-v1",
            clip: clip,
            commandId: "cmd-4"
        )
        XCTAssertEqual(command.commandType, "timeline.insert_clip")
        XCTAssertEqual(command.body["clip"]?.objectValue?["id"], .string("clip-9"))
        XCTAssertEqual(command.body["clip"]?.objectValue?["startMicros"], .string("3000000"))
        XCTAssertEqual(command.body["clip"]?.objectValue?["depthLayer"], .string("behind_subject"))
    }

    func testTransactionFactory() {
        let inner = [
            EditorCommand.updateClip(
                expectedRevision: 6,
                trackId: "track-v1",
                clipId: "clip-1",
                patch: ["name": .string("a.mov")],
                commandId: "inner-1"
            ),
            EditorCommand.rippleRemove(
                expectedRevision: 6,
                trackId: "track-v1",
                startMicros: I64Micros(0),
                endMicros: I64Micros(1000),
                commandId: "inner-2"
            )
        ]
        let command = EditorCommand.transaction(
            expectedRevision: 6,
            commands: inner,
            commandId: "cmd-5"
        )
        XCTAssertEqual(command.commandType, "transaction.apply")
        XCTAssertEqual(command.body["mode"], .string("all_or_nothing"))
        XCTAssertEqual(command.body["commands"]?.arrayValue?.count, 2)
        XCTAssertEqual(
            command.body["commands"]?.arrayValue?.first?.objectValue?["type"],
            .string("timeline.update_clip")
        )
    }

    func testCommandTypeIsNilWhenAbsent() {
        let command = EditorCommand(commandId: "cmd-x", expectedRevision: 1, body: [:])
        XCTAssertNil(command.commandType)
    }
}

// MARK: - TurnUndoGuard

final class TurnUndoGuardTests: XCTestCase {
    func testValidatesWhenRevisionMatches() throws {
        let guardSpec = TurnUndoGuard(
            turnStartRevision: 1,
            turnEndRevision: 3,
            sessionExpired: false,
            undone: false
        )
        XCTAssertNoThrow(try guardSpec.validate(currentRevision: 3))
    }

    func testDetectsRevisionConflict() {
        let guardSpec = TurnUndoGuard(
            turnStartRevision: 1,
            turnEndRevision: 3,
            sessionExpired: false,
            undone: false
        )
        XCTAssertThrowsError(try guardSpec.validate(currentRevision: 4)) { error in
            XCTAssertEqual(
                error as? NLECoreClientError,
                .turnUndoConflict(expected: 3, actual: 4)
            )
        }
    }

    func testDetectsExpiredSession() {
        let guardSpec = TurnUndoGuard(
            turnStartRevision: 1,
            turnEndRevision: 3,
            sessionExpired: true,
            undone: false
        )
        XCTAssertThrowsError(try guardSpec.validate(currentRevision: 3)) { error in
            XCTAssertEqual(error as? NLECoreClientError, .turnUndoExpired)
        }
    }

    func testDetectsAlreadyUndone() {
        let guardSpec = TurnUndoGuard(
            turnStartRevision: 1,
            turnEndRevision: 3,
            sessionExpired: false,
            undone: true
        )
        XCTAssertThrowsError(try guardSpec.validate(currentRevision: 3)) { error in
            XCTAssertEqual(error as? NLECoreClientError, .turnAlreadyUndone)
        }
    }

    func testCodableRoundTrip() throws {
        let guardSpec = TurnUndoGuard(
            turnStartRevision: 2,
            turnEndRevision: 7,
            sessionExpired: false,
            undone: false
        )
        let data = try JSONEncoder().encode(guardSpec)
        let decoded = try JSONDecoder().decode(TurnUndoGuard.self, from: data)
        XCTAssertEqual(decoded, guardSpec)
    }
}

// MARK: - FrameCodec

final class FrameCodecTests: XCTestCase {
    func testEncodeUsesFourByteBigEndianLength() throws {
        let codec = FrameCodec()
        let payload = Data("hello".utf8)
        let frame = try codec.encodeFrame(payload)

        XCTAssertEqual(frame.count, payload.count + 4)
        XCTAssertEqual(Array(frame.prefix(4)), [0x00, 0x00, 0x00, 0x05])
        XCTAssertEqual(frame.dropFirst(4), payload)

        let length = try codec.decodeFrameHeader(frame.prefix(4))
        XCTAssertEqual(length, 5)
    }

    func testEncodeHandlesLargePrefixBytes() throws {
        let codec = FrameCodec()
        let payload = Data(repeating: 0xAB, count: 0x010203)
        let frame = try codec.encodeFrame(payload)
        XCTAssertEqual(
            Array(frame.prefix(4)),
            [0x00, 0x01, 0x02, 0x03]
        )
        XCTAssertEqual(try codec.decodeFrameHeader(frame.prefix(4)), 0x010203)
    }

    func testDecodeHeaderRejectsShortAndOversizedFrames() throws {
        let codec = FrameCodec()

        XCTAssertThrowsError(try codec.decodeFrameHeader(Data())) { error in
            XCTAssertEqual(error as? NLECoreClientError, .invalidFrame)
        }
        XCTAssertThrowsError(try codec.decodeFrameHeader(Data([0x00, 0x00, 0x00]))) { error in
            XCTAssertEqual(error as? NLECoreClientError, .invalidFrame)
        }

        // Exactly 16 MiB is allowed.
        let atLimit = try codec.decodeFrameHeader(Data([0x01, 0x00, 0x00, 0x00]))
        XCTAssertEqual(atLimit, 16 * 1024 * 1024)

        // One byte over the 16 MiB limit is rejected.
        XCTAssertThrowsError(try codec.decodeFrameHeader(Data([0x01, 0x00, 0x00, 0x01]))) { error in
            XCTAssertEqual(error as? NLECoreClientError, .invalidFrame)
        }
    }

    func testEncodeRejectsOversizedPayload() {
        let codec = FrameCodec()
        let oversized = Data(count: Int(FrameCodec.maxFrameSize) + 1)
        XCTAssertThrowsError(try codec.encodeFrame(oversized)) { error in
            XCTAssertEqual(error as? NLECoreClientError, .invalidFrame)
        }
    }
}

// MARK: - Mock transport + client round trip

private actor MockTransport: NLETransport {
    struct Call: Equatable, Sendable {
        let method: String
        let params: [String: JSONValue]
        let contractVersion: String
    }

    private(set) var calls: [Call] = []
    private(set) var closed = false

    private var project: ProjectSnapshot
    private var revision: UInt64
    private var conflict: (expected: UInt64, actual: UInt64)?

    init(project: ProjectSnapshot) {
        self.project = project
        self.revision = project.revision
    }

    func setConflict(expected: UInt64, actual: UInt64) {
        conflict = (expected, actual)
    }

    func send(
        method: String,
        params: [String: JSONValue],
        contractVersion: String
    ) async throws -> JSONValue {
        calls.append(Call(method: method, params: params, contractVersion: contractVersion))

        switch method {
        case "core.health":
            return .object([
                "status": .string("ok"),
                "contractVersion": .string(contractVersion)
            ])

        case "core.project.open", "core.project.get":
            return .object(["project": try encodeProject()])

        case "core.command.apply":
            if let conflict {
                return .object([
                    "failure": .object([
                        "kind": .string("revisionConflict"),
                        "expected": .int(Int64(conflict.expected)),
                        "actual": .int(Int64(conflict.actual))
                    ])
                ])
            }
            revision += 1
            rebuildProject()
            return .object(["revision": .int(Int64(revision))])

        case "core.command.undo", "core.command.redo":
            revision += 1
            rebuildProject()
            return .object(["revision": .int(Int64(revision))])

        default:
            return .object(["ok": .bool(true)])
        }
    }

    func close() async {
        closed = true
    }

    private func rebuildProject() {
        project = ProjectSnapshot(
            schemaVersion: project.schemaVersion,
            id: project.id,
            name: project.name,
            revision: revision,
            tracks: project.tracks,
            colorGrade: project.colorGrade,
            raw: project.raw
        )
    }

    private func encodeProject() throws -> JSONValue {
        let data = try JSONEncoder().encode(project)
        return try JSONDecoder().decode(JSONValue.self, from: data)
    }
}

final class NLECoreClientTests: XCTestCase {
    func testHealthRoundTrip() async throws {
        let transport = MockTransport(project: .sampleDemo())
        let client = NLECoreClient(transport: transport)

        let result = try await client.health()
        XCTAssertEqual(result.objectValue?["status"], .string("ok"))
        XCTAssertEqual(result.objectValue?["contractVersion"], .string("1.3.0"))

        let calls = await transport.calls
        XCTAssertEqual(calls.count, 1)
        XCTAssertEqual(calls.first?.method, "core.health")
        XCTAssertEqual(calls.first?.contractVersion, "1.3.0")
    }

    func testProjectRoundTrip() async throws {
        let snapshot = ProjectSnapshot.sampleDemo()
        let transport = MockTransport(project: snapshot)
        let client = NLECoreClient(transport: transport)

        let opened = try await client.openProject(locator: "/tmp/demo")
        XCTAssertEqual(opened.id, snapshot.id)
        XCTAssertEqual(opened.name, snapshot.name)
        XCTAssertEqual(opened.tracks.count, snapshot.tracks.count)
        XCTAssertEqual(opened.colorGrade, snapshot.colorGrade)
        XCTAssertEqual(opened.tracks.first?.clips.first?.startMicros, I64Micros(0))

        let fetched = try await client.getProject()
        XCTAssertEqual(fetched, snapshot)

        let reopened = try await client.openProject(rawProject: snapshot)
        XCTAssertEqual(reopened.id, snapshot.id)
        XCTAssertEqual(reopened.schemaVersion, snapshot.schemaVersion)
    }

    func testCommandUndoRedoRoundTrip() async throws {
        let transport = MockTransport(project: .sampleDemo())
        let client = NLECoreClient(transport: transport)

        let command = EditorCommand.updateClip(
            expectedRevision: 1,
            trackId: "track-v1",
            clipId: "clip-1",
            patch: ["name": .string("renamed.mov")],
            commandId: "cmd-1"
        )
        let firstRevision = try await client.applyCommand(command)
        XCTAssertEqual(firstRevision, 2)

        let undoRevision = try await client.undo(expectedRevision: firstRevision, commandId: "cmd-2")
        XCTAssertEqual(undoRevision, 3)

        let redoRevision = try await client.redo(expectedRevision: undoRevision, commandId: "cmd-3")
        XCTAssertEqual(redoRevision, 4)

        let calls = await transport.calls
        let applyCall = try XCTUnwrap(calls.first { $0.method == "core.command.apply" })
        XCTAssertEqual(
            applyCall.params["command"]?.objectValue?["body"]?.objectValue?["type"],
            .string("timeline.update_clip")
        )
        XCTAssertEqual(applyCall.params["command"]?.objectValue?["expectedRevision"], .int(1))
        XCTAssertEqual(applyCall.params["command"]?.objectValue?["commandId"], .string("cmd-1"))

        let undoCall = try XCTUnwrap(calls.first { $0.method == "core.command.undo" })
        XCTAssertEqual(undoCall.params["expectedRevision"], .int(2))
        XCTAssertEqual(undoCall.params["commandId"], .string("cmd-2"))
    }

    func testInspectionProbeAndExportRoundTrip() async throws {
        let transport = MockTransport(project: .sampleDemo())
        let client = NLECoreClient(transport: transport)

        let timeline = try await client.inspectTimeline(atMicros: I64Micros(seconds: 1.5))
        XCTAssertEqual(timeline.objectValue?["ok"], .bool(true))

        let probe = try await client.probeMedia(locator: "/tmp/demo/intro.mov")
        XCTAssertEqual(probe.objectValue?["ok"], .bool(true))

        let export = try await client.startExport(
            locator: "/tmp/demo/out.mov",
            startMicros: .zero,
            endMicros: I64Micros(seconds: 2),
            profile: "h264"
        )
        XCTAssertEqual(export.objectValue?["ok"], .bool(true))

        let calls = await transport.calls
        let inspectCall = try XCTUnwrap(calls.first { $0.method == "core.timeline.inspect" })
        XCTAssertEqual(inspectCall.params["timeMicros"], .string("1500000"))

        let exportCall = try XCTUnwrap(calls.first { $0.method == "media.export.start" })
        let firstExport = try XCTUnwrap(exportCall.params["exports"]?.arrayValue?.first?.objectValue)
        XCTAssertEqual(firstExport["startMicros"], .string("0"))
        XCTAssertEqual(firstExport["endMicros"], .string("2000000"))
        XCTAssertEqual(firstExport["profile"], .string("h264"))
    }

    func testRevisionConflictIsSurfaced() async throws {
        let transport = MockTransport(project: .sampleDemo())
        await transport.setConflict(expected: 5, actual: 4)
        let client = NLECoreClient(transport: transport)

        let command = EditorCommand.setColorGrade(
            expectedRevision: 4,
            spec: .neutral,
            commandId: "cmd-conflict"
        )
        do {
            _ = try await client.applyCommand(command)
            XCTFail("Expected revisionConflict")
        } catch let error as NLECoreClientError {
            XCTAssertEqual(error, .revisionConflict(expected: 5, actual: 4))
        }
    }

    func testCloseForwardsToTransport() async throws {
        let transport = MockTransport(project: .sampleDemo())
        let client = NLECoreClient(transport: transport)

        await client.close()
        let closed = await transport.closed
        XCTAssertTrue(closed)
    }

    func testSnapshotEncodesAndDecodesThroughJSONValue() throws {
        let snapshot = ProjectSnapshot.sampleDemo()
        let value = try encodeToJSONValue(snapshot)
        XCTAssertEqual(value.objectValue?["id"], .string("demo-project"))
        XCTAssertEqual(
            value.objectValue?["tracks"]?.arrayValue?.first?.objectValue?["clips"]?.arrayValue?.first?
                .objectValue?["startMicros"],
            .string("0")
        )
    }
}
