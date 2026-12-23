import Foundation
import Observation
import AVFoundation
import NLECoreClient
import AutoChoreoKit
import TranscriptCutKit
import DirectorKit

// MARK: - 基础枚举

public enum SafeZonePlatform: String, CaseIterable, Identifiable, Codable, Sendable {
    case none
    case douyin
    case xiaohongshu
    case bilibili
    case wechatChannels

    public var id: String { rawValue }

    public var displayName: String {
        switch self {
        case .none: return "无安全区"
        case .douyin: return "抖音"
        case .xiaohongshu: return "小红书"
        case .bilibili: return "哔哩哔哩"
        case .wechatChannels: return "视频号"
        }
    }
}

public enum CanvasAspect: String, CaseIterable, Codable, Sendable {
    case vertical9x16
    case landscape16x9

    public var displayName: String {
        switch self {
        case .vertical9x16: return "竖屏 9:16"
        case .landscape16x9: return "横屏 16:9"
        }
    }

    public var widthOverHeight: Double {
        switch self {
        case .vertical9x16: return 9.0 / 16.0
        case .landscape16x9: return 16.0 / 9.0
        }
    }
}

// MARK: - 安全区几何计算（纯 SwiftUI 矢量绘制所需的归一化矩形）

public struct SafeZoneGuide: Equatable, Sendable {
    public let platform: SafeZonePlatform
    public let aspect: CanvasAspect

    public init(platform: SafeZonePlatform, aspect: CanvasAspect) {
        self.platform = platform
        self.aspect = aspect
    }

    private struct EdgeInsets {
        let top: Double
        let bottom: Double
        let leading: Double
        let trailing: Double
    }

    private var insets: EdgeInsets {
        switch platform {
        case .none:
            return EdgeInsets(top: 0, bottom: 0, leading: 0, trailing: 0)
        case .douyin:
            return aspect == .vertical9x16
                ? EdgeInsets(top: 0.12, bottom: 0.20, leading: 0.05, trailing: 0.18)
                : EdgeInsets(top: 0.06, bottom: 0.14, leading: 0.04, trailing: 0.12)
        case .xiaohongshu:
            return aspect == .vertical9x16
                ? EdgeInsets(top: 0.10, bottom: 0.22, leading: 0.06, trailing: 0.14)
                : EdgeInsets(top: 0.05, bottom: 0.12, leading: 0.04, trailing: 0.10)
        case .bilibili:
            return aspect == .vertical9x16
                ? EdgeInsets(top: 0.08, bottom: 0.18, leading: 0.05, trailing: 0.14)
                : EdgeInsets(top: 0.06, bottom: 0.16, leading: 0.04, trailing: 0.08)
        case .wechatChannels:
            return aspect == .vertical9x16
                ? EdgeInsets(top: 0.10, bottom: 0.20, leading: 0.05, trailing: 0.16)
                : EdgeInsets(top: 0.05, bottom: 0.14, leading: 0.04, trailing: 0.10)
        }
    }

    /// 主体内容应落在的归一化矩形。
    public var safeRect: NormalizedRect {
        let inset = insets
        let width = max(0, 1.0 - inset.leading - inset.trailing)
        let height = max(0, 1.0 - inset.top - inset.bottom)
        return NormalizedRect(x: inset.leading, y: inset.top, width: width, height: height)
    }

    /// UI 遮挡区（标题栏、字幕条、互动按钮等）归一化矩形，供矢量遮罩使用。
    public var blockedRects: [(String, NormalizedRect)] {
        guard platform != .none else { return [] }
        let inset = insets
        let midHeight = max(0, 1.0 - inset.top - inset.bottom)
        var result: [(String, NormalizedRect)] = []
        if inset.top > 0 {
            result.append(("顶部状态/标题", NormalizedRect(x: 0, y: 0, width: 1, height: inset.top)))
        }
        if inset.bottom > 0 {
            result.append(("底部字幕/导航", NormalizedRect(x: 0, y: 1 - inset.bottom, width: 1, height: inset.bottom)))
        }
        if inset.trailing > 0 {
            result.append(("右侧互动按钮", NormalizedRect(x: 1 - inset.trailing, y: inset.top, width: inset.trailing, height: midHeight)))
        }
        if inset.leading > 0 {
            result.append(("左侧安全边距", NormalizedRect(x: 0, y: inset.top, width: inset.leading, height: midHeight)))
        }
        return result
    }
}

// MARK: - 审片批注

public struct ReviewNote: Identifiable, Equatable, Codable, Sendable {
    public let id: UUID
    public var timeMicros: I64Micros
    public var category: String
    public var text: String
    public var resolved: Bool

    public init(
        id: UUID = UUID(),
        timeMicros: I64Micros,
        category: String,
        text: String,
        resolved: Bool = false
    ) {
        self.id = id
        self.timeMicros = timeMicros
        self.category = category
        self.text = text
        self.resolved = resolved
    }

    private static func formatTime(_ micros: I64Micros) -> String {
        let totalMillis = max(0, micros.rawValue) / 1000
        let ms = totalMillis % 1000
        let totalSeconds = totalMillis / 1000
        let seconds = totalSeconds % 60
        let minutes = (totalSeconds / 60) % 60
        let hours = totalSeconds / 3600
        return String(format: "%02d:%02d:%02d.%03d", hours, minutes, seconds, ms)
    }

    public static func exportMarkdown(_ notes: [ReviewNote]) -> String {
        var lines: [String] = ["# 审片批注", ""]
        let sorted = notes.sorted { $0.timeMicros < $1.timeMicros }
        for note in sorted {
            let checkbox = note.resolved ? "[x]" : "[ ]"
            let time = formatTime(note.timeMicros)
            let category = note.category.trimmingCharacters(in: .whitespacesAndNewlines)
            let text = note.text.trimmingCharacters(in: .whitespacesAndNewlines)
            lines.append("- \(checkbox) `\(time)` 【\(category)】\(text)")
        }
        if sorted.isEmpty {
            lines.append("_暂无批注_")
        }
        return lines.joined(separator: "\n")
    }
}

// MARK: - 剪辑台视图模型

@MainActor
@Observable
public final class StudioViewModel {
    public var project: ProjectSnapshot
    public var playheadMicros: I64Micros
    public var selectedClipId: String?
    public var safeZonePlatform: SafeZonePlatform
    public var canvasAspect: CanvasAspect
    public var reviewNotes: [ReviewNote]
    public var transcript: TranscriptDocument
    public var pauseProfile: PauseProfile
    public var choreoStyle: ChoreoStyle
    public var choreoAmplitude: ChoreoAmplitude
    public var latestChoreoPlan: ChoreoPlan?
    public var audioPreset: AudioPolishPreset
    public var directorPrompt: String
    public var directorChannel: DirectorChannel
    public var capsules: [ContextCapsule]
    public var pendingProposal: DirectorProposal?
    public var turnHistory: [DirectorTurnRecord]
    public var colorGrade: ColorGradeSpec
    public var selectedRecipeId: String
    public var behindSubjectEnabled: Bool

    private let transcriptCompiler = TranscriptCutCompiler()
    private let choreoPlanner = ChoreoPathPlanner()
    private let audioPipeline = AudioPolishPipeline()
    private let directorSession = DirectorSession()

    public init() {
        let demo = ProjectSnapshot.sampleDemo()
        let firstTrackId = demo.tracks.first?.id ?? "track-v1"
        let firstClipId = demo.tracks.first?.clips.first?.id ?? "clip-1"
        self.project = demo
        self.playheadMicros = .zero
        self.selectedClipId = firstClipId
        self.safeZonePlatform = .douyin
        self.canvasAspect = .vertical9x16
        self.reviewNotes = []
        self.transcript = .sampleDemo(clipId: firstClipId, trackId: firstTrackId)
        self.pauseProfile = .balanced
        self.choreoStyle = .push
        self.choreoAmplitude = .balanced
        self.latestChoreoPlan = nil
        self.audioPreset = .broadcastLoudnorm
        self.directorPrompt = ""
        self.directorChannel = .offlinePreview
        self.capsules = []
        self.pendingProposal = nil
        self.turnHistory = []
        self.colorGrade = .neutral
        self.selectedRecipeId = WebSceneRecipeLibrary.builtIn.first?.id ?? "web.hero-orb"
        self.behindSubjectEnabled = false
    }

    // MARK: 派生属性

    public var currentSafeZoneGuide: SafeZoneGuide {
        SafeZoneGuide(platform: safeZonePlatform, aspect: canvasAspect)
    }

    public var timelineDurationMicros: I64Micros {
        I64Micros(60_000_000)
    }

    public var audioPolishCommandPreview: String {
        let args = audioPipeline.ffmpegArguments(
            inputPath: "input.mov",
            outputPath: "output_polished.mov",
            preset: audioPreset
        )
        return (["ffmpeg"] + args).joined(separator: " ")
    }

    // MARK: 文稿粗剪

    public func previewTranscriptCutCount() -> Int {
        let filtered = transcriptCompiler.applyAutoFilter(
            to: transcript,
            profile: pauseProfile,
            removeRetakes: true
        )
        return transcriptCompiler.compileRemovedIntervals(from: filtered).count
    }

    public func runTranscriptAutoFilter() {
        transcript = transcriptCompiler.applyAutoFilter(
            to: transcript,
            profile: pauseProfile,
            removeRetakes: true
        )
    }

    // MARK: 智能运镜规划

    public func generateChoreoPreview() {
        let trackId = project.tracks.first?.id ?? "track-v1"
        let clipId = selectedClipId ?? project.tracks.first?.clips.first?.id ?? "clip-1"
        let duration = project.tracks.first?.clips.first?.durationMicros ?? I64Micros(10_000_000)
        let sampleObservations: [FocusObservation] = [
            FocusObservation(
                timeMicros: I64Micros(1_500_000),
                rect: NormalizedRect(x: 0.30, y: 0.22, width: 0.26, height: 0.32),
                confidence: 0.94,
                source: "face"
            ),
            FocusObservation(
                timeMicros: I64Micros(5_500_000),
                rect: NormalizedRect(x: 0.56, y: 0.35, width: 0.28, height: 0.22),
                confidence: 0.88,
                source: "text"
            )
        ]
        latestChoreoPlan = choreoPlanner.plan(
            clipId: clipId,
            trackId: trackId,
            durationMicros: duration,
            observations: sampleObservations,
            style: choreoStyle,
            amplitude: choreoAmplitude
        )
    }

    // MARK: 审片批注

    public func addReviewNote(category: String, text: String) {
        let trimmedText = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmedText.isEmpty else { return }
        let note = ReviewNote(
            timeMicros: playheadMicros,
            category: category,
            text: trimmedText
        )
        reviewNotes.append(note)
    }

    // MARK: AI 导演 Stage 1（严格零写入，绝不改 project.revision）

    public func requestDirectorProposal() async {
        let revisionBefore = project.revision
        do {
            let proposal = try await directorSession.proposeStage1(
                prompt: directorPrompt,
                capsules: capsules,
                snapshot: project,
                channel: directorChannel
            )
            pendingProposal = proposal
            turnHistory.append(
                DirectorTurnRecord(
                    id: UUID().uuidString,
                    proposal: proposal,
                    status: "proposed",
                    turnStartRevision: revisionBefore,
                    turnEndRevision: nil
                )
            )
        } catch {
            // Stage 1 不可用或离线时，保持 revision 不变，不写入任何状态。
        }
        assert(project.revision == revisionBefore, "Stage 1 不允许修改 project.revision")
    }

    // MARK: 冒烟自检

    public func runSmokeSelfCheck(daemonBinPath: String?) async throws -> [String: String] {
        var report: [String: String] = [:]

        // 1. 安全区切换
        let originalPlatform = safeZonePlatform
        let originalAspect = canvasAspect
        safeZonePlatform = .douyin
        canvasAspect = .vertical9x16
        let douyinGuide = currentSafeZoneGuide
        safeZonePlatform = .wechatChannels
        let wechatGuide = currentSafeZoneGuide
        report["safeZoneSwitch"] = (douyinGuide.safeRect != wechatGuide.safeRect) ? "ok" : "fail"
        safeZonePlatform = originalPlatform
        canvasAspect = originalAspect

        // 2. 文稿粗剪计数
        let cutCount = previewTranscriptCutCount()
        report["transcriptCutCount"] = String(cutCount)
        report["transcriptCutOk"] = cutCount > 0 ? "ok" : "fail"

        // 3. 智能运镜规划
        generateChoreoPreview()
        report["choreoPlan"] = (latestChoreoPlan?.keyframes.count ?? 0) >= 2 ? "ok" : "fail"

        // 4. Stage 1 零写入
        let revisionBefore = project.revision
        directorPrompt = "Highlight key speaking beats"
        await requestDirectorProposal()
        report["directorStage1RevisionUnchanged"] = (project.revision == revisionBefore && pendingProposal?.stage1ZeroWriteVerified == true) ? "ok" : "fail"

        // 5. 可选守护进程真实健康检查
        if let daemonBinPath {
            let tempRoot = FileManager.default.temporaryDirectory
                .appendingPathComponent("next-nle-smoke-\(UUID().uuidString)", isDirectory: true)
            try FileManager.default.createDirectory(at: tempRoot, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: tempRoot) }

            let manager = DaemonProcessManager(
                daemonURL: URL(fileURLWithPath: daemonBinPath),
                projectRoot: tempRoot
            )
            let socketURL = try await manager.start()
            let transport = UnixSocketTransport(socketPath: socketURL.path)
            let client = NLECoreClient(transport: transport)
            _ = try await client.health()
            await client.close()
            await manager.stop()
            report["daemonHealth"] = "ok"
        }

        return report
    }
}
