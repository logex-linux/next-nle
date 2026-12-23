import Foundation
import CryptoKit
import Security
import NLECoreClient

// MARK: - Context Capsules

public enum ContextCapsuleKind: String, CaseIterable, Codable, Sendable {
    case clip
    case time
    case anchor
    case canvas
}

public struct ContextCapsule: Identifiable, Equatable, Codable, Sendable {
    public let id: String
    public let targetId: String
    public let label: String
    public let kind: ContextCapsuleKind

    public init(id: String = UUID().uuidString, targetId: String, label: String, kind: ContextCapsuleKind) {
        self.id = id
        self.targetId = targetId
        self.label = label
        self.kind = kind
    }

    /// A stable, invisible wire token embedding kind + sanitized target id.
    public var wireToken: String {
        "\u{2063}\(kind.rawValue):\(sanitizedTargetId)\u{2063}"
    }

    var sanitizedTargetId: String {
        let stripped = targetId
            .replacingOccurrences(of: "\u{2063}", with: "")
            .replacingOccurrences(of: "\n", with: "")
            .replacingOccurrences(of: "\r", with: "")
        return stripped.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

public struct CapsuleCodec: Sendable {
    private static let separator: Character = "\u{2063}"

    public init() {}

    public static func encode(_ capsule: ContextCapsule) -> String {
        capsule.wireToken
    }

    public static func extract(from text: String) -> [ContextCapsule] {
        let parts = text.split(separator: separator, omittingEmptySubsequences: true)
        var capsules: [ContextCapsule] = []
        for part in parts {
            let token = String(part)
            guard let colonIndex = token.firstIndex(of: ":") else { continue }
            let kindRaw = String(token[token.startIndex..<colonIndex])
            let target = String(token[token.index(after: colonIndex)...])
            guard let kind = ContextCapsuleKind(rawValue: kindRaw), !target.isEmpty else { continue }
            let capsule = ContextCapsule(id: token, targetId: target, label: target, kind: kind)
            capsules.append(capsule)
        }
        return capsules
    }

    public static func stripSeparators(_ text: String) -> String {
        text.replacingOccurrences(of: "\u{2063}", with: "")
    }
}

// MARK: - Double Escape Stop Guard

public struct EscStopGuard: Sendable {
    private var lastEscapeMs: Int64?
    private let windowMs: Int64

    public init(windowMs: Int64 = 1000) {
        self.windowMs = windowMs
    }

    /// Registers an Escape key event. Returns `true` when two non-repeat
    /// presses land within the 1000ms window, indicating an interrupt.
    public mutating func registerEscape(at timestampMs: Int64, isRepeat: Bool) -> Bool {
        guard !isRepeat else { return false }
        if let last = lastEscapeMs, timestampMs >= last, timestampMs - last <= windowMs {
            lastEscapeMs = nil
            return true
        }
        lastEscapeMs = timestampMs
        return false
    }
}

// MARK: - Channels and Planning Models

public enum DirectorChannel: String, CaseIterable, Identifiable, Codable, Sendable {
    case openAICompatible
    case localPiCLI
    case offlinePreview

    public var id: String { rawValue }
}

public struct BeatItem: Identifiable, Equatable, Codable, Sendable {
    public let id: String
    public let timeMicros: I64Micros
    public let endMicros: I64Micros
    public let spokenCue: String
    public let visualAction: String
    public let label: String

    public init(
        id: String,
        timeMicros: I64Micros,
        endMicros: I64Micros,
        spokenCue: String,
        visualAction: String,
        label: String
    ) {
        self.id = id
        self.timeMicros = timeMicros
        self.endMicros = endMicros
        self.spokenCue = spokenCue
        self.visualAction = visualAction
        self.label = label
    }
}

public struct DirectorProposal: Identifiable, Equatable, Codable, Sendable {
    public let id: String
    public let prompt: String
    public let beats: [BeatItem]
    public let commands: [[String: JSONValue]]
    public let proposalHash: String
    public let previewSummary: String
    public let stage1ZeroWriteVerified: Bool

    public init(
        id: String,
        prompt: String,
        beats: [BeatItem],
        commands: [[String: JSONValue]],
        proposalHash: String,
        previewSummary: String,
        stage1ZeroWriteVerified: Bool
    ) {
        self.id = id
        self.prompt = prompt
        self.beats = beats
        self.commands = commands
        self.proposalHash = proposalHash
        self.previewSummary = previewSummary
        self.stage1ZeroWriteVerified = stage1ZeroWriteVerified
    }
}

public struct DirectorTurnRecord: Identifiable, Equatable, Codable, Sendable {
    public let id: String
    public let proposal: DirectorProposal
    public let status: String
    public let turnStartRevision: UInt64?
    public let turnEndRevision: UInt64?

    public init(
        id: String,
        proposal: DirectorProposal,
        status: String,
        turnStartRevision: UInt64?,
        turnEndRevision: UInt64?
    ) {
        self.id = id
        self.proposal = proposal
        self.status = status
        self.turnStartRevision = turnStartRevision
        self.turnEndRevision = turnEndRevision
    }
}

// MARK: - Errors

public enum DirectorError: Error, Equatable, LocalizedError, Sendable {
    case stage1WriteForbidden(String)
    case stage2CommandForbidden(String)
    case proposalHashMismatch
    case invalidEndpointURL
    case cliExecutableNotAllowed(String)
    case missingClient

    public var errorDescription: String? {
        switch self {
        case .stage1WriteForbidden(let name):
            return "Stage 1 attempted a forbidden tool: \(name)"
        case .stage2CommandForbidden(let name):
            return "Stage 2 attempted a forbidden command: \(name)"
        case .proposalHashMismatch:
            return "Proposal commands no longer match the approved hash."
        case .invalidEndpointURL:
            return "Endpoint URL must use https, or http on loopback only."
        case .cliExecutableNotAllowed(let name):
            return "Local CLI executable is not allowed: \(name)"
        case .missingClient:
            return "No NLE core client is attached to this session."
        }
    }
}

// MARK: - Keychain and Endpoint Security

public struct DirectorKeychainStore: Sendable {
    public static let service = "com.nextnle.director"
    public static let account = "openai-byok"

    public init() {}

    public func validateEndpointURL(_ urlString: String) throws -> URL {
        guard
            let url = URL(string: urlString),
            let scheme = url.scheme?.lowercased(),
            let host = url.host?.lowercased(),
            !host.isEmpty
        else {
            throw DirectorError.invalidEndpointURL
        }

        if scheme == "https" {
            return url
        }

        if scheme == "http" {
            let loopbackHosts: Set<String> = ["127.0.0.1", "localhost", "::1"]
            if loopbackHosts.contains(host) {
                return url
            }
        }

        throw DirectorError.invalidEndpointURL
    }

    public func redactSecret(_ text: String, secret: String) -> String {
        guard !secret.isEmpty else { return text }
        return text.replacingOccurrences(of: secret, with: "***")
    }

    // MARK: Keychain

    public func saveSecret(_ secret: String, fallbackFileURL: URL? = nil) throws {
        let data = Data(secret.utf8)
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: Self.account,
            kSecValueData as String: data
        ]
        SecItemDelete(query as CFDictionary)
        let status = SecItemAdd(query as CFDictionary, nil)
        guard status == errSecSuccess else {
            if let fallbackFileURL {
                try writeFallbackSecret(secret, to: fallbackFileURL)
                return
            }
            throw NSError(domain: Self.service, code: Int(status), userInfo: nil)
        }
    }

    public func loadSecret(fallbackFileURL: URL? = nil) throws -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: Self.account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        if status == errSecSuccess, let data = item as? Data, let value = String(data: data, encoding: .utf8) {
            return value
        }
        if let fallbackFileURL {
            return try readFallbackSecret(from: fallbackFileURL)
        }
        return nil
    }

    public func deleteSecret(fallbackFileURL: URL? = nil) throws {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: Self.service,
            kSecAttrAccount as String: Self.account
        ]
        SecItemDelete(query as CFDictionary)
        if let fallbackFileURL, FileManager.default.fileExists(atPath: fallbackFileURL.path) {
            try FileManager.default.removeItem(at: fallbackFileURL)
        }
    }

    // MARK: 0o600 File Fallback

    public func writeFallbackSecret(_ secret: String, to url: URL) throws {
        let data = Data(secret.utf8)
        let fileManager = FileManager.default
        try fileManager.createDirectory(
            at: url.deletingLastPathComponent(),
            withIntermediateDirectories: true
        )
        fileManager.createFile(
            atPath: url.path,
            contents: data,
            attributes: [.posixPermissions: 0o600]
        )
        try fileManager.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
    }

    public func readFallbackSecret(from url: URL) throws -> String? {
        guard FileManager.default.fileExists(atPath: url.path) else { return nil }
        let data = try Data(contentsOf: url)
        return String(data: data, encoding: .utf8)
    }
}

// MARK: - Gate Validator

public struct DirectorGateValidator: Sendable {
    public static let stage1AllowedTools: Set<String> = [
        "director.project.inspect",
        "director.audio.analyze_pauses",
        "director.plan.propose",
        "director.preview.render_keyframes"
    ]

    private static let stage2AllowedPrefixes: [String] = [
        "timeline.",
        "variants."
    ]

    private static let stage2AllowedExact: Set<String> = [
        "cue.accept_suggestion"
    ]

    private static let stage2DeniedPrefixes: [String] = [
        "perception.",
        "anchors.",
        "history."
    ]

    private static let commandNameKeys: [String] = [
        "type",
        "tool",
        "name",
        "command",
        "toolName"
    ]

    public init() {}

    public static func validateStage1Tool(_ name: String) throws {
        guard stage1AllowedTools.contains(name) else {
            throw DirectorError.stage1WriteForbidden(name)
        }
    }

    public static func validateStage2Command(_ body: [String: JSONValue]) throws {
        let dictionary = try jsonDictionary(from: body)
        var candidates: [String] = []
        for key in commandNameKeys {
            if let value = dictionary[key] as? String {
                let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
                if !trimmed.isEmpty {
                    candidates.append(trimmed)
                }
            }
        }
        guard !candidates.isEmpty else {
            throw DirectorError.stage2CommandForbidden("<unnamed>")
        }
        // Fail closed: every present command-type/tool key must be individually allowlisted,
        // preventing `{"type":"perception.runs.record","tool":"timeline.update_clip"}` bypasses.
        for name in candidates {
            if stage2DeniedPrefixes.contains(where: { name.hasPrefix($0) }) {
                throw DirectorError.stage2CommandForbidden(name)
            }
            let allowed = stage2AllowedExact.contains(name)
                || stage2AllowedPrefixes.contains(where: { name.hasPrefix($0) })
            guard allowed else {
                throw DirectorError.stage2CommandForbidden(name)
            }
        }
    }

    public static func computeProposalHash(commands: [[String: JSONValue]]) throws -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys]
        let data = try encoder.encode(commands)
        let digest = SHA256.hash(data: data)
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    // MARK: Helpers

    private static func jsonDictionary(from body: [String: JSONValue]) throws -> [String: Any] {
        let data = try JSONEncoder().encode(body)
        let object = try JSONSerialization.jsonObject(with: data, options: [])
        guard let dictionary = object as? [String: Any] else {
            throw DirectorError.stage2CommandForbidden("<invalid-body>")
        }
        return dictionary
    }

    private static func commandName(in dictionary: [String: Any]) -> String? {
        for key in commandNameKeys {
            if let value = dictionary[key] as? String {
                return value
            }
        }
        return nil
    }
}

// MARK: - Local CLI Transport

public actor LocalCLITransport {
    public static let allowedExecutables: Set<String> = ["pi", "codex", "claude"]

    private var activeProcesses: [Int32: Process] = [:]

    public init() {}

    public static func validateExecutableName(_ name: String) throws {
        guard allowedExecutables.contains(name) else {
            throw DirectorError.cliExecutableNotAllowed(name)
        }
    }

    public func run(
        executable: String,
        arguments: [String],
        extraEnvironment: [String: String] = [:]
    ) throws -> String {
        try Self.validateExecutableName(executable)

        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/env")
        process.arguments = [executable] + arguments
        process.environment = Self.sanitizedEnvironment(extra: extraEnvironment)

        let outPipe = Pipe()
        let errPipe = Pipe()
        process.standardOutput = outPipe
        process.standardError = errPipe

        try process.run()
        let pid = process.processIdentifier
        activeProcesses[pid] = process

        let outData = outPipe.fileHandleForReading.readDataToEndOfFile()
        let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        activeProcesses[pid] = nil

        if process.terminationStatus != 0 {
            let message = String(data: errData, encoding: .utf8) ?? "cli failed"
            throw DirectorError.cliExecutableNotAllowed("\(executable): \(message)")
        }
        return String(data: outData, encoding: .utf8) ?? ""
    }

    /// Terminates every running child and its process group.
    public func cancelAll() {
        for (pid, process) in activeProcesses {
            if process.isRunning {
                kill(-pid, SIGTERM)
                process.terminate()
            }
        }
        activeProcesses.removeAll()
    }

    private static func sanitizedEnvironment(extra: [String: String]) -> [String: String] {
        let sensitiveMarkers = ["key", "token", "secret", "password", "credential"]
        var environment: [String: String] = [
            "PATH": "/usr/local/bin:/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin",
            "HOME": NSHomeDirectory()
        ]
        for (key, value) in extra {
            let lowered = key.lowercased()
            if sensitiveMarkers.contains(where: { lowered.contains($0) }) {
                continue
            }
            environment[key] = value
        }
        return environment
    }
}

// MARK: - Director Session

public actor DirectorSession {
    private let client: NLECoreClient?

    public init(client: NLECoreClient? = nil) {
        self.client = client
    }

    /// Strictly read-only planning stage: produces a Beat Sheet plus legal
    /// Stage 2 candidate commands and never calls `applyCommand`.
    public func proposeStage1(
        prompt: String,
        capsules: [ContextCapsule],
        snapshot: ProjectSnapshot,
        channel: DirectorChannel
    ) async throws -> DirectorProposal {
        _ = snapshot

        let trimmedPrompt = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        let beats = Self.makeBeats(prompt: trimmedPrompt, capsules: capsules)
        let commands = try Self.makeStage2Commands(beats: beats, capsules: capsules)
        let hash = try DirectorGateValidator.computeProposalHash(commands: commands)
        let summary = "\(beats.count) beats, \(commands.count) commands via \(channel.rawValue)"

        return DirectorProposal(
            id: UUID().uuidString,
            prompt: trimmedPrompt,
            beats: beats,
            commands: commands,
            proposalHash: hash,
            previewSummary: summary,
            stage1ZeroWriteVerified: true
        )
    }

    /// Re-verifies the proposal hash, validates every command, then commits
    /// the whole batch atomically as a single transaction.
    public func approveStage2(
        proposal: DirectorProposal,
        expectedRevision: UInt64
    ) async throws -> DirectorTurnRecord {
        let recomputed = try DirectorGateValidator.computeProposalHash(commands: proposal.commands)
        guard recomputed == proposal.proposalHash else {
            throw DirectorError.proposalHashMismatch
        }
        for command in proposal.commands {
            try DirectorGateValidator.validateStage2Command(command)
        }
        guard let client else {
            throw DirectorError.missingClient
        }

        let subCommands = proposal.commands.map { body in
            EditorCommand(commandId: UUID().uuidString, expectedRevision: expectedRevision, body: body)
        }
        let transaction = EditorCommand.transaction(
            expectedRevision: expectedRevision,
            commands: subCommands,
            commandId: proposal.id
        )
        let endRevision = try await client.applyCommand(transaction)

        return DirectorTurnRecord(
            id: UUID().uuidString,
            proposal: proposal,
            status: "applied",
            turnStartRevision: expectedRevision,
            turnEndRevision: endRevision
        )
    }

    /// Undoes an applied turn only when the timeline is still exactly at the
    /// revision produced by that turn.
    public func undoTurn(
        _ record: DirectorTurnRecord,
        currentRevision: UInt64
    ) async throws -> UInt64 {
        guard let endRevision = record.turnEndRevision else {
            throw DirectorError.missingClient
        }
        let undoGuard = TurnUndoGuard(
            turnStartRevision: record.turnStartRevision ?? 0,
            turnEndRevision: endRevision,
            sessionExpired: false,
            undone: record.status == "undone"
        )
        try undoGuard.validate(currentRevision: currentRevision)
        guard let client else {
            throw DirectorError.missingClient
        }

        let newRevision = try await client.undo(expectedRevision: endRevision, commandId: UUID().uuidString)
        return newRevision
    }

    // MARK: Planning Helpers

    private static func makeBeats(prompt: String, capsules: [ContextCapsule]) -> [BeatItem] {
        let cue = prompt.isEmpty ? "narration" : String(prompt.prefix(48))
        let count = max(2, min(6, 2 + capsules.count))
        let beatLengthRaw: Int64 = 2_000_000

        var beats: [BeatItem] = []
        for index in 0..<count {
            let startRaw = beatLengthRaw * Int64(index)
            let start = I64Micros(startRaw)
            let end = I64Micros(startRaw + beatLengthRaw)
            let capsule = capsules.isEmpty ? nil : capsules[index % capsules.count]
            let label = capsule.map { "\($0.kind.rawValue):\($0.label)" } ?? "beat-\(index + 1)"
            let visual = capsule.map { "focus \($0.kind.rawValue) \($0.targetId)" } ?? "establishing shot"
            beats.append(
                BeatItem(
                    id: "beat-\(index + 1)",
                    timeMicros: start,
                    endMicros: end,
                    spokenCue: cue,
                    visualAction: visual,
                    label: label
                )
            )
        }
        return beats
    }

    private static func makeStage2Commands(
        beats: [BeatItem],
        capsules: [ContextCapsule]
    ) throws -> [[String: JSONValue]] {
        var raw: [[String: Any]] = []
        for beat in beats {
            raw.append([
                "type": "timeline.update_clip",
                "clipId": beat.id,
                "patch": [
                    [
                        "op": "replace",
                        "path": "/label",
                        "value": beat.label
                    ]
                ]
            ])
        }
        for capsule in capsules {
            raw.append([
                "type": "variants.upsert",
                "variant": [
                    "id": capsule.targetId,
                    "label": capsule.label
                ]
            ])
        }
        return try decodeCommands(from: raw)
    }

    private static func decodeCommands(from raw: [[String: Any]]) throws -> [[String: JSONValue]] {
        let data = try JSONSerialization.data(withJSONObject: raw, options: [])
        return try JSONDecoder().decode([[String: JSONValue]].self, from: data)
    }
}

// MARK: - Web Scene Recipes

public struct WebSceneRecipe: Identifiable, Equatable, Codable, Sendable {
    public let id: String
    public let name: String
    public let sceneKind: String
    public let summary: String
    public let defaultDurationMicros: I64Micros

    public init(
        id: String,
        name: String,
        sceneKind: String,
        summary: String,
        defaultDurationMicros: I64Micros
    ) {
        self.id = id
        self.name = name
        self.sceneKind = sceneKind
        self.summary = summary
        self.defaultDurationMicros = defaultDurationMicros
    }
}

public struct WebSceneRecipeLibrary: Sendable {
    public static let builtIn: [WebSceneRecipe] = [
        WebSceneRecipe(
            id: "web.hero-orb",
            name: "Hero Orb",
            sceneKind: "graphics.orb",
            summary: "A single glowing orb with gentle parallax drift.",
            defaultDurationMicros: I64Micros(4_000_000)
        ),
        WebSceneRecipe(
            id: "web.data-ribbon",
            name: "Data Ribbon",
            sceneKind: "graphics.ribbon",
            summary: "A flowing data ribbon revealing metric callouts.",
            defaultDurationMicros: I64Micros(5_000_000)
        ),
        WebSceneRecipe(
            id: "web.title-card",
            name: "Title Card",
            sceneKind: "text.title",
            summary: "A kinetic title card for chapter openings.",
            defaultDurationMicros: I64Micros(3_000_000)
        )
    ]

    public init() {}
}

// MARK: - Color Grade Presets

public struct ColorGradePresetStore: Sendable {
    public init() {}

    public static let presets: [(id: String, name: String, spec: ColorGradeSpec)] = [
        (id: "clean_editorial", name: "Clean Editorial", spec: .neutral),
        (
            id: "cine_warm",
            name: "Cine Warm",
            spec: ColorGradeSpec(
                enabled: true,
                preset: "cine_warm",
                temperature: 0.14,
                tint: 0.02,
                exposure: 0.05,
                contrast: 0.12,
                saturation: 0.08,
                highlights: -0.06,
                shadows: 0.04,
                fade: 0.03,
                vignette: 0.15,
                grain: 0.08
            )
        ),
        (
            id: "noir_mono",
            name: "Noir Mono",
            spec: ColorGradeSpec(
                enabled: true,
                preset: "noir_mono",
                temperature: -0.05,
                tint: 0.0,
                exposure: 0.0,
                contrast: 0.28,
                saturation: -1.0,
                highlights: 0.08,
                shadows: -0.10,
                fade: 0.05,
                vignette: 0.25,
                grain: 0.14
            )
        )
    ]
}
