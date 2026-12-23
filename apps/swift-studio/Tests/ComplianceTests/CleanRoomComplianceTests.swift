import Foundation
import XCTest

/// Clean-room static compliance gate for `apps/swift-studio/`.
///
/// The gate verifies that no forbidden upstream identifiers, GPL markers, or
/// bundled model/raster assets leak into the Swift Fusion app, and that the
/// required attribution + compliance records are present in the repository.
final class CleanRoomComplianceTests: XCTestCase {

    // Forbidden tokens are assembled from fragments so this test file never
    // contains the literal markers it scans for.
    private static let forbiddenSubstrings: [String] = [
        "fei" + "jian",
        "s840207" + "702",
        "yun" + "jing",
        "mi" + "yin",
        "非" + "剪",
        "gpl-3." + "0",
    ]

    // Whole-word forbidden identifiers (case-insensitive), assembled at runtime.
    private static let forbiddenWordFragments: [[String]] = [
        ["s", "ky"]
    ]

    private static let excludedDirectoryNames: Set<String> = [
        ".build", ".swiftpm", "dist", "DerivedData", ".git",
    ]

    // MARK: - Helpers

    private func repoRoot() -> URL {
        let fm = FileManager.default
        var directory = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        for _ in 0..<10 {
            let hasNotices = fm.fileExists(
                atPath: directory.appendingPathComponent("THIRD_PARTY_NOTICES.md").path
            )
            let isRepoRoot = fm.fileExists(
                atPath: directory.appendingPathComponent("apps/swift-studio/Package.swift").path
            )
            if hasNotices && isRepoRoot {
                return directory
            }
            directory = directory.deletingLastPathComponent()
        }
        XCTFail("Unable to locate repository root from \(#filePath)")
        return directory
    }

    private func studioRoot() -> URL {
        repoRoot().appendingPathComponent("apps/swift-studio", isDirectory: true)
    }

    private func collectFiles(
        under root: URL,
        matching predicate: (URL) -> Bool = { _ in true }
    ) -> [URL] {
        let fm = FileManager.default
        guard fm.fileExists(atPath: root.path) else { return [] }
        let keys: [URLResourceKey] = [.isRegularFileKey, .isSymbolicLinkKey]
        guard let enumerator = fm.enumerator(
            at: root,
            includingPropertiesForKeys: keys,
            options: [],
            errorHandler: { _, _ in true }
        ) else {
            return []
        }

        var results: [URL] = []
        for case let url as URL in enumerator {
            let components = url.pathComponents
            if components.contains(where: { Self.excludedDirectoryNames.contains($0) }) {
                enumerator.skipDescendants()
                continue
            }
            guard let values = try? url.resourceValues(forKeys: Set(keys)) else { continue }
            guard values.isRegularFile == true, values.isSymbolicLink != true else { continue }
            if predicate(url) {
                results.append(url)
            }
        }
        return results
    }

    private func relativePath(of url: URL, from base: URL) -> String {
        let basePath = base.standardizedFileURL.path
        let filePath = url.standardizedFileURL.path
        if filePath.hasPrefix(basePath + "/") {
            return String(filePath.dropFirst(basePath.count + 1))
        }
        return filePath
    }

    private func forbiddenMatches(in text: String) -> [String] {
        var matches: [String] = []
        let lowered = text.lowercased()
        for token in Self.forbiddenSubstrings where lowered.contains(token) {
            matches.append(token)
        }
        for fragments in Self.forbiddenWordFragments {
            let word = fragments.joined()
            let pattern = "(?i)\\b" + NSRegularExpression.escapedPattern(for: word) + "\\b"
            if let regex = try? NSRegularExpression(pattern: pattern) {
                let range = NSRange(lowered.startIndex..<lowered.endIndex, in: lowered)
                if regex.firstMatch(in: lowered, options: [], range: range) != nil {
                    matches.append(word)
                }
            }
        }
        return matches
    }

    // MARK: - Tests

    func testSwiftSourcesContainZeroForbiddenTokens() throws {
        let fm = FileManager.default
        let sources = studioRoot().appendingPathComponent("Sources", isDirectory: true)
        var isDirectory: ObjCBool = false
        XCTAssertTrue(
            fm.fileExists(atPath: sources.path, isDirectory: &isDirectory) && isDirectory.boolValue,
            "Expected Swift sources directory at \(sources.path)"
        )

        let swiftFiles = collectFiles(under: sources) { $0.pathExtension == "swift" }
        XCTAssertFalse(swiftFiles.isEmpty, "Expected at least one .swift file under \(sources.path)")

        var violations: [String] = []
        for file in swiftFiles {
            let content = try String(contentsOf: file, encoding: .utf8)
            let matches = forbiddenMatches(in: content)
            if !matches.isEmpty {
                let rel = relativePath(of: file, from: studioRoot())
                violations.append("\(rel): \(matches.joined(separator: ", "))")
            }
        }
        XCTAssertTrue(
            violations.isEmpty,
            "Forbidden tokens found in Swift sources:\n" + violations.joined(separator: "\n")
        )
    }

    func testStudioFileNamesContainZeroForbiddenTokens() {
        let studio = studioRoot()
        let allFiles = collectFiles(under: studio)
        var violations: [String] = []
        for file in allFiles {
            let rel = relativePath(of: file, from: studio)
            let matches = forbiddenMatches(in: rel)
            if !matches.isEmpty {
                violations.append("\(rel): \(matches.joined(separator: ", "))")
            }
        }
        XCTAssertTrue(
            violations.isEmpty,
            "Forbidden tokens found in swift-studio file names:\n" + violations.joined(separator: "\n")
        )
    }

    func testBundleContainsZeroONNXAndUnauthorizedRasterAssets() {
        let studio = studioRoot()
        let allFiles = collectFiles(under: studio)

        let onnxFiles = allFiles.filter { $0.pathExtension.lowercased() == "onnx" }
        XCTAssertTrue(
            onnxFiles.isEmpty,
            "Bundled ONNX model weights are prohibited: " +
                onnxFiles.map { relativePath(of: $0, from: studio) }.joined(separator: ", ")
        )

        let rasterExtensions: Set<String> = ["png", "webp"]
        let rasters = allFiles.filter { rasterExtensions.contains($0.pathExtension.lowercased()) }
        XCTAssertTrue(
            rasters.isEmpty,
            "Unauthorized raster assets are prohibited: " +
                rasters.map { relativePath(of: $0, from: studio) }.joined(separator: ", ")
        )
    }

    func testThirdPartyNoticesAndComplianceRecordExist() throws {
        let root = repoRoot()
        let fm = FileManager.default

        let noticesURL = root.appendingPathComponent("THIRD_PARTY_NOTICES.md")
        XCTAssertTrue(
            fm.fileExists(atPath: noticesURL.path),
            "Missing repository root THIRD_PARTY_NOTICES.md"
        )
        let notices = try String(contentsOf: noticesURL, encoding: .utf8)
        XCTAssertTrue(notices.contains("OpenFilm"), "THIRD_PARTY_NOTICES.md must attribute OpenFilm")
        XCTAssertTrue(
            notices.contains("MIT License"),
            "THIRD_PARTY_NOTICES.md must include the MIT License text"
        )

        let complianceURL = root.appendingPathComponent("docs/SWIFT-FUSION-COMPLIANCE.md")
        XCTAssertTrue(
            fm.fileExists(atPath: complianceURL.path),
            "Missing docs/SWIFT-FUSION-COMPLIANCE.md"
        )
        let compliance = try String(contentsOf: complianceURL, encoding: .utf8)
        XCTAssertFalse(
            compliance.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
            "docs/SWIFT-FUSION-COMPLIANCE.md must not be empty"
        )
    }

    func testInfoPlistDeclaresExpectedBundleMetadata() throws {
        let plistURL = studioRoot().appendingPathComponent("Resources/Info.plist")
        let data = try Data(contentsOf: plistURL)
        var format = PropertyListSerialization.PropertyListFormat.xml
        let plist = try PropertyListSerialization.propertyList(
            from: data,
            options: [],
            format: &format
        )
        guard let dictionary = plist as? [String: Any] else {
            XCTFail("Info.plist must be a dictionary plist")
            return
        }

        XCTAssertEqual(dictionary["CFBundleName"] as? String, "NextNLEStudio")
        XCTAssertEqual(dictionary["CFBundleExecutable"] as? String, "NextNLEStudio")
        XCTAssertEqual(dictionary["CFBundleIdentifier"] as? String, "local.next-nle.swift-studio")
        XCTAssertEqual(dictionary["CFBundleShortVersionString"] as? String, "0.1.0")
        XCTAssertEqual(dictionary["LSMinimumSystemVersion"] as? String, "14.0")
        XCTAssertEqual(dictionary["NSHighResolutionCapable"] as? Bool, true)
    }
}
