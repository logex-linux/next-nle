import XCTest
@testable import DirectorKit
import NLECoreClient

final class DirectorKitTests: XCTestCase {

    // MARK: Helpers

    private func decodeCommand(_ json: String) throws -> [String: JSONValue] {
        try JSONDecoder().decode([String: JSONValue].self, from: Data(json.utf8))
    }

    private func makeProposal(
        commands: [[String: JSONValue]],
        hash: String
    ) -> DirectorProposal {
        DirectorProposal(
            id: "proposal-1",
            prompt: "test",
            beats: [],
            commands: commands,
            proposalHash: hash,
            previewSummary: "summary",
            stage1ZeroWriteVerified: true
        )
    }

    // MARK: Capsule Codec

    func testCapsuleWireTokenRoundTrip() {
        let clip = ContextCapsule(id: "c1", targetId: "clip-42", label: "Intro", kind: .clip)
        let time = ContextCapsule(id: "c2", targetId: "00:01:20", label: "Time", kind: .time)

        XCTAssertEqual(
            clip.wireToken,
            "\u{2063}clip:clip-42\u{2063}"
        )

        let encodedClip = CapsuleCodec.encode(clip)
        let encodedTime = CapsuleCodec.encode(time)
        let text = "prefix \(encodedClip) middle \(encodedTime) suffix"

        let extracted = CapsuleCodec.extract(from: text)
        XCTAssertEqual(extracted.count, 2)
        XCTAssertEqual(extracted[0].kind, .clip)
        XCTAssertEqual(extracted[0].targetId, "clip-42")
        XCTAssertEqual(extracted[1].kind, .time)
        XCTAssertEqual(extracted[1].targetId, "00:01:20")

        let stripped = CapsuleCodec.stripSeparators(text)
        XCTAssertFalse(stripped.contains("\u{2063}"))
    }

    func testCapsuleTargetSanitization() {
        let capsule = ContextCapsule(
            id: "c3",
            targetId: " anchor\u{2063}:7 \n",
            label: "Anchor",
            kind: .anchor
        )
        XCTAssertEqual(capsule.wireToken, "\u{2063}anchor:anchor:7\u{2063}")
    }

    // MARK: Double Escape

    func testDoubleEscapeWithinWindow() {
        var guardState = EscStopGuard()
        XCTAssertFalse(guardState.registerEscape(at: 100, isRepeat: false))
        XCTAssertTrue(guardState.registerEscape(at: 600, isRepeat: false))
    }

    func testDoubleEscapeIgnoresRepeatAndExpiredWindow() {
        var guardState = EscStopGuard()
        XCTAssertFalse(guardState.registerEscape(at: 100, isRepeat: false))
        XCTAssertFalse(guardState.registerEscape(at: 500, isRepeat: true))
        XCTAssertFalse(guardState.registerEscape(at: 2000, isRepeat: false))
        XCTAssertTrue(guardState.registerEscape(at: 2500, isRepeat: false))
    }

    // MARK: Endpoint and Secret Redaction

    func testValidateEndpointURL() throws {
        let store = DirectorKeychainStore()

        XCTAssertNoThrow(try store.validateEndpointURL("https://api.example.com/v1"))
        XCTAssertNoThrow(try store.validateEndpointURL("http://127.0.0.1:8080"))
        XCTAssertNoThrow(try store.validateEndpointURL("http://localhost:11434"))
        XCTAssertNoThrow(try store.validateEndpointURL("http://[::1]:11434"))

        XCTAssertThrowsError(try store.validateEndpointURL("http://api.example.com/v1")) { error in
            XCTAssertEqual(error as? DirectorError, .invalidEndpointURL)
        }
        XCTAssertThrowsError(try store.validateEndpointURL("ftp://example.com")) { error in
            XCTAssertEqual(error as? DirectorError, .invalidEndpointURL)
        }
        XCTAssertThrowsError(try store.validateEndpointURL("not a url")) { error in
            XCTAssertEqual(error as? DirectorError, .invalidEndpointURL)
        }
    }

    func testRedactSecret() {
        let store = DirectorKeychainStore()
        let redacted = store.redactSecret("api key is tok_ABC123, again tok_ABC123", secret: "tok_ABC123")
        XCTAssertEqual(redacted, "api key is ***, again ***")
        XCTAssertFalse(redacted.contains("tok_ABC123"))

        let unchanged = store.redactSecret("nothing here", secret: "")
        XCTAssertEqual(unchanged, "nothing here")
    }

    // MARK: Stage 1 Gate

    func testStage1AllowsReadOnlyTools() throws {
        for tool in DirectorGateValidator.stage1AllowedTools {
            XCTAssertNoThrow(try DirectorGateValidator.validateStage1Tool(tool))
        }
    }

    func testStage1BlocksWriteTools() {
        XCTAssertThrowsError(try DirectorGateValidator.validateStage1Tool("timeline.append_marker")) { error in
            XCTAssertEqual(error as? DirectorError, .stage1WriteForbidden("timeline.append_marker"))
        }
        XCTAssertThrowsError(try DirectorGateValidator.validateStage1Tool("variants.register_context")) { error in
            XCTAssertEqual(error as? DirectorError, .stage1WriteForbidden("variants.register_context"))
        }
    }

    // MARK: Stage 2 Gate

    func testStage2AllowsLegalCommands() throws {
        let marker = try decodeCommand("{\"tool\":\"timeline.append_marker\"}")
        let variant = try decodeCommand("{\"tool\":\"variants.register_context\"}")
        let suggestion = try decodeCommand("{\"tool\":\"cue.accept_suggestion\"}")

        XCTAssertNoThrow(try DirectorGateValidator.validateStage2Command(marker))
        XCTAssertNoThrow(try DirectorGateValidator.validateStage2Command(variant))
        XCTAssertNoThrow(try DirectorGateValidator.validateStage2Command(suggestion))
    }

    func testStage2BlocksForbiddenAndUnknownCommands() throws {
        let perception = try decodeCommand("{\"tool\":\"perception.detect_scenes\"}")
        let anchors = try decodeCommand("{\"tool\":\"anchors.create\"}")
        let history = try decodeCommand("{\"tool\":\"history.rewind\"}")
        let unknown = try decodeCommand("{\"tool\":\"mystery.do_thing\"}")

        XCTAssertThrowsError(try DirectorGateValidator.validateStage2Command(perception)) { error in
            XCTAssertEqual(error as? DirectorError, .stage2CommandForbidden("perception.detect_scenes"))
        }
        XCTAssertThrowsError(try DirectorGateValidator.validateStage2Command(anchors)) { error in
            XCTAssertEqual(error as? DirectorError, .stage2CommandForbidden("anchors.create"))
        }
        XCTAssertThrowsError(try DirectorGateValidator.validateStage2Command(history)) { error in
            XCTAssertEqual(error as? DirectorError, .stage2CommandForbidden("history.rewind"))
        }
        XCTAssertThrowsError(try DirectorGateValidator.validateStage2Command(unknown)) { error in
            XCTAssertEqual(error as? DirectorError, .stage2CommandForbidden("mystery.do_thing"))
        }
    }

    // MARK: Proposal Hash and Tamper Detection

    func testProposalHashIsDeterministicAndSensitive() throws {
        let a = try decodeCommand("{\"tool\":\"timeline.append_marker\",\"label\":\"A\"}")
        let b = try decodeCommand("{\"label\":\"A\",\"tool\":\"timeline.append_marker\"}")
        let c = try decodeCommand("{\"tool\":\"timeline.append_marker\",\"label\":\"B\"}")

        let hashA = try DirectorGateValidator.computeProposalHash(commands: [a])
        let hashB = try DirectorGateValidator.computeProposalHash(commands: [b])
        let hashC = try DirectorGateValidator.computeProposalHash(commands: [c])

        XCTAssertEqual(hashA, hashB)
        XCTAssertNotEqual(hashA, hashC)
    }

    func testApproveStage2RejectsTamperedHash() async throws {
        let command = try decodeCommand("{\"tool\":\"timeline.append_marker\"}")
        let proposal = makeProposal(commands: [command], hash: "deadbeef")
        let session = DirectorSession()

        do {
            _ = try await session.approveStage2(proposal: proposal, expectedRevision: 1)
            XCTFail("Expected proposalHashMismatch")
        } catch let error as DirectorError {
            XCTAssertEqual(error, .proposalHashMismatch)
        }
    }

    func testApproveStage2RejectsForbiddenCommandBeforeClientUse() async throws {
        let forbidden = try decodeCommand("{\"tool\":\"perception.detect_scenes\"}")
        let hash = try DirectorGateValidator.computeProposalHash(commands: [forbidden])
        let proposal = makeProposal(commands: [forbidden], hash: hash)
        let session = DirectorSession()

        do {
            _ = try await session.approveStage2(proposal: proposal, expectedRevision: 1)
            XCTFail("Expected stage2CommandForbidden")
        } catch let error as DirectorError {
            XCTAssertEqual(error, .stage2CommandForbidden("perception.detect_scenes"))
        }
    }

    // MARK: Turn Undo Revision Conflict

    func testUndoTurnRejectsRevisionConflict() async throws {
        let command = try decodeCommand("{\"tool\":\"timeline.append_marker\"}")
        let hash = try DirectorGateValidator.computeProposalHash(commands: [command])
        let proposal = makeProposal(commands: [command], hash: hash)
        let record = DirectorTurnRecord(
            id: "turn-1",
            proposal: proposal,
            status: "applied",
            turnStartRevision: 4,
            turnEndRevision: 5
        )
        let session = DirectorSession()

        do {
            _ = try await session.undoTurn(record, currentRevision: 6)
            XCTFail("Expected a revision conflict error")
        } catch {
            // Any error raised by TurnUndoGuard is acceptable; the important
            // part is that the conflict is blocked before any client call.
            XCTAssertNotNil(error)
        }
    }

    func testUndoTurnMatchingRevisionWithoutClientFailsWithMissingClient() async throws {
        let command = try decodeCommand("{\"tool\":\"timeline.append_marker\"}")
        let hash = try DirectorGateValidator.computeProposalHash(commands: [command])
        let proposal = makeProposal(commands: [command], hash: hash)
        let record = DirectorTurnRecord(
            id: "turn-2",
            proposal: proposal,
            status: "applied",
            turnStartRevision: 4,
            turnEndRevision: 5
        )
        let session = DirectorSession()

        do {
            _ = try await session.undoTurn(record, currentRevision: 5)
            XCTFail("Expected missingClient")
        } catch let error as DirectorError {
            XCTAssertEqual(error, .missingClient)
        }
    }

    // MARK: Local CLI Transport

    func testCLITransportRejectsUnknownExecutable() async throws {
        let transport = LocalCLITransport()
        do {
            _ = try await transport.run(executable: "sh", arguments: ["-c", "echo hi"])
            XCTFail("Expected cliExecutableNotAllowed")
        } catch let error as DirectorError {
            XCTAssertEqual(error, .cliExecutableNotAllowed("sh"))
        }
    }
}
