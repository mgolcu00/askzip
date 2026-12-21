import NaturalLanguage
import Foundation
let m = NLContextualEmbedding(language: .english)!
try m.load()
func vec(_ s: String) -> [Float] {
  var v = [Double](repeating: 0, count: m.dimension); var n = 0.0
  if let r = try? m.embeddingResult(for: s, language: .english) {
    r.enumerateTokenVectors(in: s.startIndex..<s.endIndex) { t, _ in for i in 0..<v.count { v[i] += t[i] }; n += 1; return true }
  }
  return v.map { Float($0 / max(n, 1)) }
}
func run(_ inp: String, _ out: String) throws {
  let a = try JSONSerialization.jsonObject(with: Data(contentsOf: URL(fileURLWithPath: inp))) as! [[Any]]
  var d = Data(); let t = Date()
  for r in a { autoreleasepool { vec(r[1] as! String).withUnsafeBytes { d.append(contentsOf: $0) } } }
  try d.write(to: URL(fileURLWithPath: out)); print(out, a.count, "ms/adet", Date().timeIntervalSince(t) * 1000 / Double(a.count), "dim", m.dimension)
}
try run("chunks.json", "chunks.f32"); try run("queries.json", "queries.f32")
