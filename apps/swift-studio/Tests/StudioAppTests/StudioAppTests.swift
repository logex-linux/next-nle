import XCTest
@testable import StudioApp
import NLECoreClient

final class StudioAppTests: XCTestCase {

    // MARK: - 安全区几何

    func testSafeZoneGuidesAreValidNormalizedRects() {
        let platforms: [SafeZonePlatform] = [.douyin, .xiaohongshu, .bilibili, .wechatChannels]
        let aspects: [CanvasAspect] = [.vertical9x16, .landscape16x9]

        for platform in platforms {
            for aspect in aspects {
                let guide = SafeZoneGuide(platform: platform, aspect: aspect)
                let safe = guide.safeRect

                XCTAssertGreaterThanOrEqual(safe.x, 0, "\(platform) \(aspect) safe.x")
                XCTAssertGreaterThanOrEqual(safe.y, 0, "\(platform) \(aspect) safe.y")
                XCTAssertGreaterThan(safe.width, 0, "\(platform) \(aspect) safe.width")
                XCTAssertGreaterThan(safe.height, 0, "\(platform) \(aspect) safe.height")
                XCTAssertLessThanOrEqual(safe.x + safe.width, 1.0 + 1e-9, "\(platform) \(aspect) safe right")
                XCTAssertLessThanOrEqual(safe.y + safe.height, 1.0 + 1e-9, "\(platform) \(aspect) safe bottom")

                for (label, rect) in guide.blockedRects {
                    XCTAssertGreaterThanOrEqual(rect.x, 0, "\(platform) \(label) x")
                    XCTAssertGreaterThanOrEqual(rect.y, 0, "\(platform) \(label) y")
                    XCTAssertGreaterThanOrEqual(rect.width, 0, "\(platform) \(label) width")
                    XCTAssertGreaterThanOrEqual(rect.height, 0, "\(platform) \(label) height")
                    XCTAssertLessThanOrEqual(rect.x + rect.width, 1.0 + 1e-9, "\(platform) \(label) right")
                    XCTAssertLessThanOrEqual(rect.y + rect.height, 1.0 + 1e-9, "\(platform) \(label) bottom")
                }
            }
        }
    }

    func testNoneSafeZoneIsFullCanvas() {
        let guide = SafeZoneGuide(platform: .none, aspect: .vertical9x16)
        XCTAssertEqual(guide.safeRect.x, 0, accuracy: 1e-9)
        XCTAssertEqual(guide.safeRect.y, 0, accuracy: 1e-9)
        XCTAssertEqual(guide.safeRect.width, 1, accuracy: 1e-9)
        XCTAssertEqual(guide.safeRect.height, 1, accuracy: 1e-9)
        XCTAssertTrue(guide.blockedRects.isEmpty)
    }

    // MARK: - 审片批注 Markdown

    func testReviewNoteExportMarkdown() {
        let notes: [ReviewNote] = [
            ReviewNote(timeMicros: I64Micros(2_500_000), category: "节奏", text: "第二句太快"),
            ReviewNote(timeMicros: I64Micros(500_000), category: "字幕", text: "字幕错字", resolved: true)
        ]

        let markdown = ReviewNote.exportMarkdown(notes)

        XCTAssertTrue(markdown.hasPrefix("# 审片批注"))
        // 排序后 00:00:00.500 应先出现
        let firstRange = markdown.range(of: "00:00:00.500")
        let secondRange = markdown.range(of: "00:00:02.500")
        XCTAssertNotNil(firstRange)
        XCTAssertNotNil(secondRange)
        if let first = firstRange, let second = secondRange {
            XCTAssertLessThan(first.lowerBound, second.lowerBound)
        }
        XCTAssertTrue(markdown.contains("[x]"))
        XCTAssertTrue(markdown.contains("[ ]"))
        XCTAssertTrue(markdown.contains("【字幕】字幕错字"))
        XCTAssertTrue(markdown.contains("【节奏】第二句太快"))
    }

    // MARK: - 视图模型

    @MainActor
    func testSafeZoneSwitching() {
        let viewModel = StudioViewModel()
        viewModel.canvasAspect = .vertical9x16

        viewModel.safeZonePlatform = .douyin
        let douyin = viewModel.currentSafeZoneGuide.safeRect

        viewModel.safeZonePlatform = .wechatChannels
        let wechat = viewModel.currentSafeZoneGuide.safeRect

        XCTAssertNotEqual(douyin, wechat)
    }

    @MainActor
    func testTranscriptCutCount() {
        let viewModel = StudioViewModel()
        let count = viewModel.previewTranscriptCutCount()
        XCTAssertGreaterThanOrEqual(count, 0)
    }

    @MainActor
    func testChoreoPlanGenerated() {
        let viewModel = StudioViewModel()
        viewModel.generateChoreoPreview()
        XCTAssertNotNil(viewModel.latestChoreoPlan)
    }

    @MainActor
    func testAddReviewNote() {
        let viewModel = StudioViewModel()
        viewModel.playheadMicros = I64Micros(1_000_000)
        viewModel.addReviewNote(category: "通用", text: "   ")
        XCTAssertTrue(viewModel.reviewNotes.isEmpty)

        viewModel.addReviewNote(category: "通用", text: "测试批注")
        XCTAssertEqual(viewModel.reviewNotes.count, 1)
        XCTAssertEqual(viewModel.reviewNotes.first?.timeMicros, I64Micros(1_000_000))
    }

    @MainActor
    func testDirectorStage1DoesNotChangeRevision() async {
        let viewModel = StudioViewModel()
        let revisionBefore = viewModel.project.revision
        await viewModel.requestDirectorProposal()
        XCTAssertEqual(viewModel.project.revision, revisionBefore)
    }
}
