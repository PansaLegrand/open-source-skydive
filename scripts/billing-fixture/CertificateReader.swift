// B09 sandbox only. The caller owns the file grant and supplies bounded snapshots.
// Extract facts from a narrow text template. This code cannot open another file,
// follow a link, submit anything or authorize a change.
import CryptoKit
import Foundation
import PDFKit

struct CertificateSnapshot {
  let source: String
  let data: Data
}

struct Fact: Encodable, Equatable {
  let source: String
  let sha256: String
  let page: Int
  let line: Int
  let field: String
  let value: String
  let issued: String
  let expires: String
  let method = "pdfText"
}

struct EvidenceIssue: Error, Encodable, Equatable {
  let reason: String
  let source: String
  let page: Int?
  let field: String?

  init(_ reason: String, _ source: String, _ page: Int? = nil, _ field: String? = nil) {
    self.reason = reason
    self.source = source
    self.page = page
    self.field = field
  }
}

struct CertificateResult: Encodable, Equatable {
  let evidence: [Fact]
  let issues: [EvidenceIssue]
  var fields: [String: String]? {
    guard issues.isEmpty else { return nil }
    return Dictionary(evidence.map { ($0.field, $0.value) }, uniquingKeysWith: { first, _ in first })
  }
  var status: String { fields == nil ? "blocked" : "ready" }

  private enum CodingKeys: String, CodingKey { case status, fields, evidence, issues }
  func encode(to encoder: Encoder) throws {
    var output = encoder.container(keyedBy: CodingKeys.self)
    try output.encode(status, forKey: .status)
    try output.encode(fields, forKey: .fields) // Always include an explicit null when blocked.
    try output.encode(evidence, forKey: .evidence)
    try output.encode(issues, forKey: .issues)
  }
}

enum CertificateReader {
  private static let labels = [
    "Legal name": "name", "Registered address": "address", "Tax ID": "id",
    "Issued": "issued", "Expires": "expires",
  ]
  private static let required = ["name", "address", "id"]
  private struct Span {
    let page: Int
    let line: Int
    let value: String
  }

  // Strict calendar validation keeps lexicographic date comparisons well defined.
  private static func validDate(_ value: String) -> Bool {
    guard value.range(of: #"^[0-9]{4}-[0-9]{2}-[0-9]{2}$"#, options: .regularExpression) != nil else {
      return false
    }
    let parts = value.split(separator: "-").compactMap { Int($0) }
    var calendar = Calendar(identifier: .gregorian)
    calendar.timeZone = TimeZone(secondsFromGMT: 0)!
    let ymd = DateComponents(year: parts[0], month: parts[1], day: parts[2])
    guard let date = calendar.date(from: ymd) else { return false }
    return calendar.dateComponents([.year, .month, .day], from: date) == ymd
  }

  private static func validValue(_ value: String, field: String) -> Bool {
    if field == "issued" || field == "expires" { return validDate(value) }
    let pattern = field == "id" ? #"^[A-Z0-9][A-Z0-9-]{1,31}$"# :
      #"^[A-Za-z0-9][A-Za-z0-9 ,.'-]{0,118}[A-Za-z0-9.]$"#
    return value.range(of: pattern, options: .regularExpression) != nil
  }

  private static func extract(_ snapshot: CertificateSnapshot, at date: String) throws -> [Fact] {
    let source = snapshot.source
    guard snapshot.data.count <= 512 * 1024,
      let pdf = PDFDocument(data: snapshot.data) else { throw EvidenceIssue("invalidPDF", source) }
    guard !pdf.isEncrypted, !pdf.isLocked else { throw EvidenceIssue("locked", source) }
    guard (1...8).contains(pdf.pageCount) else { throw EvidenceIssue("pageLimit", source) }
    var values: [String: Span] = [:]
    for index in 0..<pdf.pageCount {
      let number = index + 1
      guard let page = pdf.page(at: index) else { throw EvidenceIssue("unreadable", source, number) }
      guard page.annotations.isEmpty else { throw EvidenceIssue("annotation", source, number) }
      guard let text = page.string, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
      else { throw EvidenceIssue("needsOCR", source, number) }
      guard text.utf8.count <= 8192 else { throw EvidenceIssue("textLimit", source, number) }
      for (lineIndex, raw) in text.components(separatedBy: "\n").enumerated() {
        let line = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if line.isEmpty { continue }
        guard let separator = line.range(of: ": "), let field = labels[String(line[..<separator.lowerBound])]
        else { throw EvidenceIssue("unexpectedText", source, number) }
        let value = String(line[separator.upperBound...])
        guard validValue(value, field: field) else {
          throw EvidenceIssue("invalidValue", source, number, field)
        }
        if let prior = values[field] {
          throw EvidenceIssue(prior.value == value ? "duplicate" : "conflict", source, number, field)
        }
        values[field] = Span(page: number, line: lineIndex + 1, value: value)
      }
    }

    func span(_ field: String) throws -> Span {
      guard let found = values[field] else { throw EvidenceIssue("missing", source, nil, field) }
      return found
    }
    let issued = try span("issued")
    let expires = try span("expires")
    guard issued.value <= date else { throw EvidenceIssue("future", source, issued.page, "issued") }
    guard expires.value >= date else { throw EvidenceIssue("expired", source, expires.page, "expires") }
    let digest = SHA256.hash(data: snapshot.data).map { String(format: "%02x", $0) }.joined()
    return try required.map { field in
      let fact = try span(field)
      return Fact(source: source, sha256: digest, page: fact.page, line: fact.line, field: field,
                  value: fact.value, issued: issued.value, expires: expires.value)
    }
  }

  // Evidence order is stable even when a directory lists the same files differently.
  // Require every granted source and preserve opposing claims for local review.
  static func read(_ snapshots: [CertificateSnapshot], granted: Set<String>, at date: String)
    -> CertificateResult {
    guard validDate(date), (2...8).contains(granted.count), snapshots.count == granted.count,
      Set(snapshots.map(\.source)) == granted else {
      return CertificateResult(evidence: [], issues: [EvidenceIssue("scope", "batch")])
    }
    var facts: [Fact] = []
    var issues: [EvidenceIssue] = []
    for snapshot in snapshots.sorted(by: { $0.source < $1.source }) {
      do {
        facts += try extract(snapshot, at: date)
      } catch let issue as EvidenceIssue {
        issues.append(issue)
      } catch {
        issues.append(EvidenceIssue("unreadable", snapshot.source))
      }
    }
    for field in required {
      let evidence = facts.filter { $0.field == field }
      if Set(evidence.map(\.value)).count > 1 {
        issues += evidence.map { EvidenceIssue("conflict", $0.source, $0.page, field) }
      }
    }
    return CertificateResult(evidence: facts, issues: issues)
  }
}
