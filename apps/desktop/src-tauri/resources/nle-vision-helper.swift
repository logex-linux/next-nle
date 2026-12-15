import Foundation
import Vision
import AppKit

/// Bounded Apple Vision semantic analyzer for the next-nle perception lane.
///
/// Two bounded inputs are supported:
///  - `--file PATH`: decode one PNG/JPEG and print the detection array;
///  - stdin: one JSON header line `{"width":W,"height":H}` followed by exactly
///    W*H*4 straight RGBA8 bytes.
///
/// Output is one JSON array of normalized detections (`x`, `y`, `width`,
/// `height`, `confidence`). No clock, network, random source or writable path is
/// used.

struct Detection: Codable {
    let x: Double
    let y: Double
    let width: Double
    let height: Double
    let confidence: Double
}

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(2)
}

func readByte() -> UInt8? {
    let data = FileHandle.standardInput.readData(ofLength: 1)
    return data.isEmpty ? nil : data[0]
}

func readHeader() -> (Int, Int) {
    var bytes: [UInt8] = []
    while let byte = readByte() {
        if byte == 0x0a { break }
        bytes.append(byte)
        if bytes.count > 256 { fail("header too long") }
    }
    guard !bytes.isEmpty,
          let object = try? JSONSerialization.jsonObject(with: Data(bytes)) as? [String: Any],
          let width = object["width"] as? Int,
          let height = object["height"] as? Int,
          width > 0, height > 0, width <= 8192, height <= 8192 else {
        fail("invalid header")
    }
    return (width, height)
}

func analyze(_ image: CGImage) {
    let request = VNDetectHumanRectanglesRequest()
    request.upperBodyOnly = false
    let handler = VNImageRequestHandler(cgImage: image, options: [:])
    do {
        try handler.perform([request])
    } catch {
        fail("Vision request failed: \(error)")
    }
    var detections: [Detection] = []
    for observation in request.results ?? [] {
        let box = observation.boundingBox
        let confidence = Double(observation.confidence)
        let rawX = Double(box.origin.x)
        let rawY = 1.0 - Double(box.origin.y + box.size.height)
        let rawW = Double(box.size.width)
        let rawH = Double(box.size.height)
        let x = max(0.0, min(1.0, rawX))
        let y = max(0.0, min(1.0, rawY))
        let right = max(x, min(1.0, rawX + rawW))
        let bottom = max(y, min(1.0, rawY + rawH))
        let w = right - x
        let h = bottom - y
        guard x.isFinite, y.isFinite, w.isFinite, h.isFinite,
              confidence.isFinite, confidence >= 0, confidence <= 1,
              w > 0, h > 0 else { continue }
        detections.append(Detection(x: x, y: y, width: w, height: h, confidence: confidence))
    }
    detections.sort { left, right in
        if left.x != right.x { return left.x < right.x }
        if left.y != right.y { return left.y < right.y }
        if left.width != right.width { return left.width < right.width }
        return left.confidence < right.confidence
    }
    let encoder = JSONEncoder()
    encoder.outputFormatting = [.sortedKeys]
    guard let data = try? encoder.encode(detections),
          let text = String(data: data, encoding: .utf8) else { fail("encode failed") }
    print(text)
}

let args = Array(CommandLine.arguments.dropFirst())
if args.contains("--health") {
    print("{\"ok\":true,\"model\":\"VNDetectHumanRectangles\"}")
    exit(0)
}
if let fileIndex = args.firstIndex(of: "--file"), fileIndex + 1 < args.count {
    let path = args[fileIndex + 1]
    guard let image = NSImage(contentsOfFile: path),
          let cg = image.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
        fail("image load failed")
    }
    analyze(cg)
    exit(0)
}

let (width, height) = readHeader()
let byteCount = width * height * 4
var pixels = Data()
while pixels.count < byteCount {
    let chunk = FileHandle.standardInput.readData(ofLength: min(byteCount - pixels.count, 1 << 20))
    if chunk.isEmpty { fail("truncated RGBA input") }
    pixels.append(chunk)
}
guard let provider = CGDataProvider(data: pixels as CFData),
      let image = CGImage(
        width: width,
        height: height,
        bitsPerComponent: 8,
        bitsPerPixel: 32,
        bytesPerRow: width * 4,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.last.rawValue),
        provider: provider,
        decode: nil,
        shouldInterpolate: false,
        intent: .defaultIntent
      ) else {
    fail("RGBA image could not be created")
}
analyze(image)
