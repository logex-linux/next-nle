import SwiftUI
import Foundation
import AVFoundation
import NLECoreClient
import AutoChoreoKit
import TranscriptCutKit
import DirectorKit

// MARK: - 同屏配色（≤6 色，零第三方图片/图标）

enum StudioPalette {
    static let background = Color(red: 0.09, green: 0.10, blue: 0.12)
    static let panel = Color(red: 0.14, green: 0.15, blue: 0.18)
    static let accent = Color(red: 0.29, green: 0.56, blue: 0.89)
    static let primaryText = Color(red: 0.92, green: 0.93, blue: 0.95)
    static let secondaryText = Color(red: 0.60, green: 0.63, blue: 0.68)
    static let warning = Color(red: 0.90, green: 0.45, blue: 0.35)
}

// MARK: - App 入口（由 main.swift 调用 NextNLEStudioApp.main()）

struct NextNLEStudioApp: App {
    @State private var model = StudioViewModel()

    var body: some Scene {
        WindowGroup {
            StudioRootView()
                .environment(model)
                .preferredColorScheme(.dark)
        }
        .windowStyle(.hiddenTitleBar)
    }
}

// MARK: - 根视图：三栏剪辑台

struct StudioRootView: View {
    @Environment(StudioViewModel.self) private var model

    var body: some View {
        HSplitView {
            LeftSidebarView()
                .frame(minWidth: 260, idealWidth: 300, maxWidth: 380)

            CenterColumnView()
                .frame(minWidth: 480, idealWidth: 720)

            RightSidebarView()
                .frame(minWidth: 300, idealWidth: 360, maxWidth: 460)
        }
        .background(StudioPalette.background)
        .foregroundStyle(StudioPalette.primaryText)
    }
}

// MARK: - 左栏：素材 / 文稿粗剪 / 智能运镜 / 音频整理

struct LeftSidebarView: View {
    @Environment(StudioViewModel.self) private var model

    var body: some View {
        @Bindable var model = model
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                sectionHeader("素材")
                AssetsSection()

                Divider().overlay(StudioPalette.secondaryText)

                sectionHeader("文稿粗剪")
                VStack(alignment: .leading, spacing: 8) {
                    Text("可剪片段：\(model.previewTranscriptCutCount())")
                        .font(.callout)
                        .foregroundStyle(StudioPalette.secondaryText)
                    Button("应用文稿自动粗剪") {
                        model.runTranscriptAutoFilter()
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(StudioPalette.accent)
                }

                Divider().overlay(StudioPalette.secondaryText)

                sectionHeader("智能运镜")
                VStack(alignment: .leading, spacing: 8) {
                    Text("风格：\(String(describing: model.choreoStyle))")
                        .font(.callout)
                        .foregroundStyle(StudioPalette.secondaryText)
                    Text("幅度：\(String(describing: model.choreoAmplitude))")
                        .font(.callout)
                        .foregroundStyle(StudioPalette.secondaryText)
                    Button("生成运镜预览") {
                        model.generateChoreoPreview()
                    }
                    .buttonStyle(.bordered)
                    .tint(StudioPalette.accent)
                    Text(model.latestChoreoPlan == nil ? "尚未生成" : "已生成运镜方案")
                        .font(.caption)
                        .foregroundStyle(model.latestChoreoPlan == nil ? StudioPalette.secondaryText : StudioPalette.accent)
                }

                Divider().overlay(StudioPalette.secondaryText)

                sectionHeader("音频整理")
                VStack(alignment: .leading, spacing: 8) {
                    Picker("预设", selection: $model.audioPreset) {
                        ForEach(AudioPolishPreset.allCases) { preset in
                            Text(preset.rawValue).tag(preset)
                        }
                    }
                    .pickerStyle(.menu)
                    Text(model.audioPolishCommandPreview)
                        .font(.system(.caption2, design: .monospaced))
                        .foregroundStyle(StudioPalette.secondaryText)
                        .lineLimit(3)
                }
            }
            .padding(16)
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .background(StudioPalette.panel)
    }

    private func sectionHeader(_ title: String) -> some View {
        Text(title)
            .font(.headline)
            .foregroundStyle(StudioPalette.primaryText)
    }
}

struct AssetsSection: View {
    @Environment(StudioViewModel.self) private var model

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(0..<4, id: \.self) { index in
                HStack(spacing: 8) {
                    Rectangle()
                        .fill(StudioPalette.background)
                        .frame(width: 44, height: 32)
                        .overlay(
                            Rectangle().stroke(StudioPalette.accent, lineWidth: 1)
                        )
                    VStack(alignment: .leading, spacing: 2) {
                        Text("素材 \(index + 1)")
                            .font(.callout)
                            .foregroundStyle(StudioPalette.primaryText)
                        Text("时长 00:0\(index + 1)")
                            .font(.caption)
                            .foregroundStyle(StudioPalette.secondaryText)
                    }
                    Spacer()
                }
            }
        }
    }
}

// MARK: - 中栏：预览画布 + 批注 + 时间线

struct CenterColumnView: View {
    var body: some View {
        VStack(spacing: 0) {
            PreviewCanvasSection()
                .frame(maxHeight: .infinity)
            Divider().overlay(StudioPalette.secondaryText)
            ReviewNotesView()
                .frame(height: 140)
            Divider().overlay(StudioPalette.secondaryText)
            TimelineView()
                .frame(height: 200)
        }
        .background(StudioPalette.background)
    }
}

struct PreviewCanvasSection: View {
    @Environment(StudioViewModel.self) private var model

    var body: some View {
        @Bindable var model = model
        VStack(spacing: 8) {
            HStack {
                Picker("安全区", selection: $model.safeZonePlatform) {
                    ForEach(SafeZonePlatform.allCases) { platform in
                        Text(platform.displayName).tag(platform)
                    }
                }
                .pickerStyle(.menu)
                .frame(maxWidth: 200)

                Picker("画幅", selection: $model.canvasAspect) {
                    ForEach(CanvasAspect.allCases, id: \.self) { aspect in
                        Text(aspect.displayName).tag(aspect)
                    }
                }
                .pickerStyle(.segmented)
                .frame(maxWidth: 240)

                Spacer()

                Text("Revision \(String(describing: model.project.revision))")
                    .font(.caption)
                    .foregroundStyle(StudioPalette.secondaryText)
            }
            .padding(.horizontal, 16)
            .padding(.top, 12)

            GeometryReader { proxy in
                let aspect = model.canvasAspect.widthOverHeight
                let available = proxy.size
                let maxWidth = available.width - 32
                let maxHeight = available.height - 24
                let width = min(maxWidth, maxHeight * aspect)
                let height = width / aspect

                ZStack {
                    SafeZoneOverlayView(guide: model.currentSafeZoneGuide)
                        .background(StudioPalette.background)
                        .overlay(
                            Rectangle()
                                .stroke(StudioPalette.panel, lineWidth: 2)
                        )
                        .frame(width: width, height: height)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 12)
        }
    }
}

// MARK: - 纯矢量安全区遮罩

struct SafeZoneOverlayView: View {
    let guide: SafeZoneGuide

    var body: some View {
        GeometryReader { geo in
            let w = geo.size.width
            let h = geo.size.height

            ZStack(alignment: .topLeading) {
                // 主体占位（纯矢量）
                Rectangle()
                    .fill(StudioPalette.panel)
                    .frame(
                        width: guide.safeRect.width * w,
                        height: guide.safeRect.height * h
                    )
                    .position(
                        x: (guide.safeRect.x + guide.safeRect.width / 2) * w,
                        y: (guide.safeRect.y + guide.safeRect.height / 2) * h
                    )

                // 遮挡区（纯矢量矩形）
                ForEach(Array(guide.blockedRects.enumerated()), id: \.offset) { _, item in
                    Rectangle()
                        .fill(StudioPalette.background.opacity(0.65))
                        .frame(
                            width: item.1.width * w,
                            height: item.1.height * h
                        )
                        .position(
                            x: (item.1.x + item.1.width / 2) * w,
                            y: (item.1.y + item.1.height / 2) * h
                        )
                }

                // 安全区边框
                Rectangle()
                    .stroke(StudioPalette.accent, lineWidth: 2)
                    .frame(
                        width: guide.safeRect.width * w,
                        height: guide.safeRect.height * h
                    )
                    .position(
                        x: (guide.safeRect.x + guide.safeRect.width / 2) * w,
                        y: (guide.safeRect.y + guide.safeRect.height / 2) * h
                    )

                // 平台标签
                Text(guide.platform.displayName)
                    .font(.caption)
                    .foregroundStyle(StudioPalette.primaryText)
                    .padding(6)
                    .background(StudioPalette.panel.opacity(0.9))
                    .padding(8)

                // 中心十字（Path 矢量）
                Path { path in
                    path.move(to: CGPoint(x: w / 2, y: 0))
                    path.addLine(to: CGPoint(x: w / 2, y: h))
                    path.move(to: CGPoint(x: 0, y: h / 2))
                    path.addLine(to: CGPoint(x: w, y: h / 2))
                }
                .stroke(StudioPalette.secondaryText.opacity(0.25), lineWidth: 1)
            }
        }
    }
}

// MARK: - 审片批注栏

struct ReviewNotesView: View {
    @Environment(StudioViewModel.self) private var model
    @State private var draftText: String = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("审片批注")
                    .font(.headline)
                    .foregroundStyle(StudioPalette.primaryText)
                Spacer()
                Text("\(model.reviewNotes.count) 条")
                    .font(.caption)
                    .foregroundStyle(StudioPalette.secondaryText)
            }
            .padding(.horizontal, 16)
            .padding(.top, 10)

            ScrollView {
                VStack(alignment: .leading, spacing: 4) {
                    ForEach(model.reviewNotes) { note in
                        HStack(spacing: 6) {
                            Rectangle()
                                .fill(note.resolved ? StudioPalette.accent : StudioPalette.warning)
                                .frame(width: 3, height: 16)
                            Text("【\(note.category)】\(note.text)")
                                .font(.caption)
                                .foregroundStyle(StudioPalette.primaryText)
                            Spacer()
                        }
                    }
                    if model.reviewNotes.isEmpty {
                        Text("暂无批注，可在下方输入并添加。")
                            .font(.caption)
                            .foregroundStyle(StudioPalette.secondaryText)
                    }
                }
                .padding(.horizontal, 16)
            }

            HStack(spacing: 8) {
                TextField("输入批注内容…", text: $draftText)
                    .textFieldStyle(.roundedBorder)
                Button("添加") {
                    model.addReviewNote(category: "通用", text: draftText)
                    draftText = ""
                }
                .buttonStyle(.borderedProminent)
                .tint(StudioPalette.accent)
            }
            .padding(.horizontal, 16)
            .padding(.bottom, 10)
        }
        .background(StudioPalette.panel)
    }
}

// MARK: - 多轨微秒时间线

struct TimelineView: View {
    @Environment(StudioViewModel.self) private var model

    private let tracks: [String] = ["V1 视频", "A1 人声", "A2 音乐"]

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("时间线")
                    .font(.headline)
                    .foregroundStyle(StudioPalette.primaryText)
                Spacer()
                Text("播放头 \(microsToTimecode(model.playheadMicros))")
                    .font(.caption)
                    .foregroundStyle(StudioPalette.secondaryText)
            }
            .padding(.horizontal, 16)
            .padding(.top, 10)

            GeometryReader { geo in
                let width = geo.size.width - 32
                let duration = max(1, model.timelineDurationMicros.rawValue)
                let playheadRatio = min(max(Double(model.playheadMicros.rawValue) / Double(duration), 0), 1)

                ZStack(alignment: .topLeading) {
                    VStack(spacing: 6) {
                        ForEach(Array(tracks.enumerated()), id: \.offset) { index, name in
                            HStack(spacing: 8) {
                                Text(name)
                                    .font(.caption2)
                                    .foregroundStyle(StudioPalette.secondaryText)
                                    .frame(width: 56, alignment: .leading)
                                GeometryReader { rowGeo in
                                    let rowWidth = rowGeo.size.width
                                    ZStack(alignment: .leading) {
                                        Rectangle()
                                            .fill(StudioPalette.panel)
                                        // 片段（纯矢量矩形）
                                        Rectangle()
                                            .fill(StudioPalette.accent.opacity(index == 1 ? 0.85 : 0.55))
                                            .frame(width: rowWidth * 0.4)
                                            .offset(x: rowWidth * 0.05)
                                        Rectangle()
                                            .fill(StudioPalette.accent.opacity(0.35))
                                            .frame(width: rowWidth * 0.3)
                                            .offset(x: rowWidth * 0.5)
                                    }
                                }
                                .frame(height: 32)
                            }
                        }
                    }

                    // 播放头
                    Rectangle()
                        .fill(StudioPalette.warning)
                        .frame(width: 2)
                        .offset(x: 56 + 8 + width * playheadRatio, y: 0)
                }
                .padding(.horizontal, 16)
            }
            .frame(maxHeight: .infinity)
            .padding(.bottom, 10)
        }
        .background(StudioPalette.panel)
    }

    private func microsToTimecode(_ micros: I64Micros) -> String {
        let totalSeconds = max(0, micros.rawValue) / 1_000_000
        let seconds = totalSeconds % 60
        let minutes = (totalSeconds / 60) % 60
        return String(format: "%02d:%02d", minutes, seconds)
    }
}

// MARK: - 右栏：AI 导演 + Inspector

struct RightSidebarView: View {
    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                DirectorPanel()
                Divider().overlay(StudioPalette.secondaryText)
                InspectorPanel()
            }
            .padding(16)
        }
        .background(StudioPalette.panel)
    }
}

struct DirectorPanel: View {
    @Environment(StudioViewModel.self) private var model

    var body: some View {
        @Bindable var model = model
        VStack(alignment: .leading, spacing: 10) {
            Text("AI 导演")
                .font(.headline)
                .foregroundStyle(StudioPalette.primaryText)

            TextField("描述你的剪辑意图…", text: $model.directorPrompt, axis: .vertical)
                .textFieldStyle(.roundedBorder)
                .lineLimit(3...5)

            Button("请求提案（Stage 1 · 零写入）") {
                Task { await model.requestDirectorProposal() }
            }
            .buttonStyle(.borderedProminent)
            .tint(StudioPalette.accent)
            .frame(maxWidth: .infinity, alignment: .leading)

            if let proposal = model.pendingProposal {
                VStack(alignment: .leading, spacing: 4) {
                    Text("待确认提案（Stage 1 零写入已验证）")
                        .font(.caption)
                        .foregroundStyle(StudioPalette.secondaryText)
                    Text(proposal.previewSummary)
                        .font(.callout)
                        .foregroundStyle(StudioPalette.primaryText)
                    Text("Beats: \(proposal.beats.count) · Hash: \(proposal.proposalHash.prefix(12))")
                        .font(.caption2)
                        .foregroundStyle(StudioPalette.secondaryText)
                }
                .padding(8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(StudioPalette.background)
            } else {
                Text("尚无提案。Stage 1 仅生成建议，不会改动工程。")
                    .font(.caption)
                    .foregroundStyle(StudioPalette.secondaryText)
            }

            if !model.turnHistory.isEmpty {
                Text("历史轮次：\(model.turnHistory.count)")
                    .font(.caption)
                    .foregroundStyle(StudioPalette.secondaryText)
            }
        }
    }
}

struct InspectorPanel: View {
    @Environment(StudioViewModel.self) private var model

    var body: some View {
        @Bindable var model = model
        VStack(alignment: .leading, spacing: 12) {
            Text("Inspector")
                .font(.headline)
                .foregroundStyle(StudioPalette.primaryText)

            // 调色
            VStack(alignment: .leading, spacing: 6) {
                Text("调色")
                    .font(.subheadline)
                    .foregroundStyle(StudioPalette.secondaryText)
                Text("当前：\(String(describing: model.colorGrade))")
                    .font(.caption)
                    .foregroundStyle(StudioPalette.primaryText)
            }

            // behind_subject
            Toggle("behind_subject 主体遮蔽", isOn: $model.behindSubjectEnabled)
                .toggleStyle(.switch)
                .tint(StudioPalette.accent)

            // nleScene v2 配方
            VStack(alignment: .leading, spacing: 6) {
                Text("nleScene v2 配方")
                    .font(.subheadline)
                    .foregroundStyle(StudioPalette.secondaryText)
                TextField("配方 ID", text: $model.selectedRecipeId)
                    .textFieldStyle(.roundedBorder)
            }

            // 导出
            VStack(alignment: .leading, spacing: 6) {
                Text("导出")
                    .font(.subheadline)
                    .foregroundStyle(StudioPalette.secondaryText)
                HStack(spacing: 8) {
                    Button("FFV1 无损归档") {
                        // 导出动作占位（不改变工程状态）
                    }
                    .buttonStyle(.bordered)
                    .tint(StudioPalette.accent)
                    Button("C05 成片") {
                        // 导出动作占位（不改变工程状态）
                    }
                    .buttonStyle(.bordered)
                    .tint(StudioPalette.accent)
                }
            }

            // Markdown 导出预览
            VStack(alignment: .leading, spacing: 6) {
                Text("批注 Markdown")
                    .font(.subheadline)
                    .foregroundStyle(StudioPalette.secondaryText)
                ScrollView {
                    Text(ReviewNote.exportMarkdown(model.reviewNotes))
                        .font(.system(.caption, design: .monospaced))
                        .foregroundStyle(StudioPalette.primaryText)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(height: 120)
                .padding(8)
                .background(StudioPalette.background)
            }
        }
    }
}
