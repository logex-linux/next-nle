import Foundation

let studioArguments = CommandLine.arguments

if studioArguments.contains("--smoke-test") {
    var daemonBinPath: String? = nil
    if let index = studioArguments.firstIndex(of: "--daemon-bin"),
       index + 1 < studioArguments.count {
        daemonBinPath = studioArguments[index + 1]
    }

    Task { @MainActor in
        do {
            let viewModel = StudioViewModel()
            let report = try await viewModel.runSmokeSelfCheck(daemonBinPath: daemonBinPath)
            if let data = try? JSONSerialization.data(
                withJSONObject: report,
                options: [.prettyPrinted, .sortedKeys]
            ), let json = String(data: data, encoding: .utf8) {
                print(json)
            } else {
                print("{}")
            }
            exit(0)
        } catch {
            FileHandle.standardError.write(Data("smoke test failed: \(error)\n".utf8))
            exit(1)
        }
    }
    dispatchMain()
} else {
    NextNLEStudioApp.main()
}
