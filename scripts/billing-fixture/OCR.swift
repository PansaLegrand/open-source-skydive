// B09 image-only benchmark. Only synthetic scans enter the recognizer.
// Recognition may vary by OS. A high confidence score cannot authorize use.
import Foundation
import Vision
import CoreText
import CryptoKit
import PDFKit

enum ProbeError: Error { case failed }
let width = 1088, height = 288
let reference = ["Legal name: Synthetic Company A", "Registered address: Synthetic address A", "Tax ID: T-001"]

func canvas() throws -> CGContext {
  guard let c = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
      bytesPerRow: width, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue)
  else { throw ProbeError.failed }
  c.setFillColor(gray: 1, alpha: 1)
  c.fill(CGRect(x: 0, y: 0, width: width, height: height))
  c.setFillColor(gray: 0, alpha: 1)
  return c
}

// Synthetic grayscale scan. The PDF holds pixels with no selectable text.
func scan(_ id: String?) throws -> Data {
  let c = try canvas()
  if let id {
    let font = CTFontCreateWithName("Menlo" as CFString, 40, nil)
    for (i, line) in [reference[0], reference[1], "Tax ID: " + id].enumerated() {
      let attributed = NSAttributedString(string: line, attributes: [.font: font])
      c.textPosition = CGPoint(x: 48, y: 215 - 80 * i)
      CTLineDraw(CTLineCreateWithAttributedString(attributed), c)
    }
  } else {
    c.fill(CGRect(x: 180, y: 50, width: 720, height: 48))
  }
  guard let pixels = c.data else { throw ProbeError.failed }
  let image = Data(bytes: pixels, count: width * height)
  let commands = "q \(width) 0 0 \(height) 0 0 cm /Raster Do Q\n"
  let objects = [
    "<< /Type /Catalog /Pages 2 0 R >>",
    "<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 \(width) \(height)] /Resources << /XObject << /Raster 4 0 R >> >> /Contents 5 0 R >>",
    "<< /Type /XObject /Subtype /Image /Width \(width) /Height \(height) /BitsPerComponent 8 /ColorSpace /DeviceGray /Length \(image.count) >>\nstream\n",
    "<< /Length \(commands.utf8.count) >>\nstream\n\(commands)endstream",
  ]
  var doc = Data("%PDF-1.4\n".utf8)
  var xref = "xref\n0 6\n0000000000 65535 f \n"
  for (index, object) in objects.enumerated() {
    xref += String(format: "%010d 00000 n \n", doc.count)
    doc += Data("\(index+1) 0 obj\n\(object)".utf8)
    if index == 3 { doc += image; doc += Data("\nendstream".utf8) }
    doc += Data("\nendobj\n".utf8)
  }
  doc += Data("\(xref)trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n\(doc.count)\n%%EOF\n".utf8)
  return doc
}

struct Span: Encodable {
  let text: String, confidence: Float
  let bounds: [Double]  // Vision normalized x, y, w, h from the lower left.
}
struct Review: Encodable {
  let source: String, sha256: String
  let page = 1, method = "visionOCR"
  let spans: [Span], reason: String
  let status = "blocked", approved = false
}
func reviewPDF(_ data: Data, source: String) throws -> Review {
  guard let doc = CGDataProvider(data: data as CFData).flatMap(CGPDFDocument.init),
        doc.numberOfPages == 1, let page = doc.page(at: 1),
        let rawPage = PDFDocument(data: data)?.page(at: 0),
        (rawPage.string ?? "").isEmpty else { throw ProbeError.failed }
  let c = try canvas()
  c.drawPDFPage(page)
  guard let raster = c.makeImage() else { throw ProbeError.failed }
  let request = VNRecognizeTextRequest()
  request.revision = VNRecognizeTextRequestRevision3
  request.recognitionLevel = .accurate
  request.usesLanguageCorrection = false
  request.recognitionLanguages = ["en-US"]
  try VNImageRequestHandler(cgImage: raster, options: [:]).perform([request])
  let spans = (request.results ?? []).sorted { $0.boundingBox.midY > $1.boundingBox.midY }.compactMap { row -> Span? in
    guard let best = row.topCandidates(1).first else { return nil }
    let box = row.boundingBox
    return Span(text: best.string, confidence: best.confidence, bounds: [box.minX,box.minY,box.width,box.height])
  }
  let reason = spans.count != reference.count ? "unreadable" :
               spans.map(\.text) == reference ? "manualReview" : "conflict"
  return Review(source: source, sha256: SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined(),
                spans: spans, reason: reason)
}

// Compare against the generator only after extraction. A review can never be
// promoted by a confidence score or agreement with the digital reference.
struct Trial: Encodable {
  let review: Review
  let expectedTaxLine: String?
  let falseAgreement: Bool
  init(_ alias: String, _ id: String?) throws {
    expectedTaxLine = id.map { "Tax ID: " + $0 }
    let evidence = try reviewPDF(scan(id), source: alias + ".pdf")
    falseAgreement = expectedTaxLine != reference[2] && evidence.spans.map(\.text) == reference
    review = evidence
  }
}

@main enum OCR {
  static func main() {
    guard CommandLine.arguments.count == 1 else { exit(2) }
    do {
      let cases = try [
        "match": Trial("match", "T-001"),
        "ambiguous": Trial("ambiguous", "T-O01"),
        "unreadable": Trial("unreadable", nil)
      ]
      guard cases["match"]?.review.spans.map(\.text) == reference,
            cases["unreadable"]?.review.reason == "unreadable",
            Set(cases.values.map { $0.review.sha256 }).count == cases.count,
            cases.values.allSatisfy({ $0.review.status == "blocked" && !$0.review.approved })
      else { throw ProbeError.failed }
      let encoder = JSONEncoder()
      encoder.outputFormatting = .sortedKeys
      FileHandle.standardOutput.write(try encoder.encode(cases) + Data([10]))
    } catch {
      FileHandle.standardError.write(Data("Vision OCR fixture unavailable.\n".utf8))
      exit(1)
    }
  }
}
