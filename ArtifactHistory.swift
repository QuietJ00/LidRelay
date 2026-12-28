import Foundation

struct ArtifactTextDiff {
    enum Kind: Equatable { case same, removed, added }
    struct Line: Equatable {
        let kind: Kind
        let old: Int?
        let new: Int?
        let text: String
    }
    /// 1부터 시작하는 줄 번호 범위. 이 범위 안의 차이는 계산하지 못했다.
    struct Gap: Equatable {
        let old: Range<Int>
        let new: Range<Int>
    }
    enum Outcome: Equatable {
        case identical, changed
        case partial(Gap)
        case unavailable(String)
    }
    struct Hunk: Equatable {
        /// lines 배열 안의 위치.
        let lines: Range<Int>
        let old: Range<Int>
        let new: Range<Int>
        var header: String {
            let oldStart = old.isEmpty ? old.lowerBound - 1 : old.lowerBound
            let newStart = new.isEmpty ? new.lowerBound - 1 : new.lowerBound
            return "@@ -\(oldStart),\(old.count) +\(newStart),\(new.count) @@"
        }
    }
    private enum Step {
        case same(Int, Int)
        case removed(Int)
        case added(Int)
    }

    static let maxBytes = 2_097_152
    static let maxLines = 100_000

    let outcome: Outcome
    let lines: [Line]
    let finalNewlineChanged: Bool
    var added: Int { lines.reduce(0) { $0 + ($1.kind == .added ? 1 : 0) } }
    var removed: Int { lines.reduce(0) { $0 + ($1.kind == .removed ? 1 : 0) } }

    /// UTF-8 바이트 단위로 정확히 비교한다 (NFC/NFD·CRLF 차이도 변경으로 드러낸다).
    /// 줄 수와 편집 수에 비례해 시간이 걸리므로 메인 스레드 밖에서 호출한다.
    static func compute(old: String, new: String, maxEdits: Int = 1000) -> ArtifactTextDiff {
        guard old.utf8.count <= maxBytes, new.utf8.count <= maxBytes else {
            return ArtifactTextDiff(
                outcome: .unavailable("텍스트 비교는 2 MB까지 지원합니다."), lines: [], finalNewlineChanged: false)
        }
        let a = Array(old.utf8)
        let b = Array(new.utf8)
        guard let left = split(a), let right = split(b) else {
            return ArtifactTextDiff(
                outcome: .unavailable("줄 수가 너무 많아 비교할 수 없습니다."), lines: [], finalNewlineChanged: false)
        }
        if a == b {
            let same = left.lines.indices.map {
                Line(kind: .same, old: $0 + 1, new: $0 + 1, text: display(left.lines[$0]))
            }
            return ArtifactTextDiff(outcome: .identical, lines: same, finalNewlineChanged: false)
        }
        var ids: [ArraySlice<UInt8>: Int] = [:]
        func token(_ line: ArraySlice<UInt8>) -> Int {
            if let id = ids[line] { return id }
            let id = ids.count
            ids[line] = id
            return id
        }
        let x = left.lines.map(token)
        let y = right.lines.map(token)
        var head = 0
        while head < x.count, head < y.count, x[head] == y[head] { head += 1 }
        var tail = 0
        while tail < x.count - head, tail < y.count - head, x[x.count - 1 - tail] == y[y.count - 1 - tail] {
            tail += 1
        }
        var out: [Line] = []
        for i in 0..<head { out.append(Line(kind: .same, old: i + 1, new: i + 1, text: display(left.lines[i]))) }
        let midA = Array(x[head..<(x.count - tail)])
        let midB = Array(y[head..<(y.count - tail)])
        let steps: [Step]?
        if midA.isEmpty || midB.isEmpty {
            steps = midA.indices.map { Step.removed($0) } + midB.indices.map { Step.added($0) }
        } else {
            steps = myers(midA, midB, limit: maxEdits)
        }
        if let steps {
            for step in steps {
                switch step {
                case .same(let i, let j):
                    out.append(
                        Line(kind: .same, old: head + i + 1, new: head + j + 1, text: display(left.lines[head + i])))
                case .removed(let i):
                    out.append(Line(kind: .removed, old: head + i + 1, new: nil, text: display(left.lines[head + i])))
                case .added(let j):
                    out.append(Line(kind: .added, old: nil, new: head + j + 1, text: display(right.lines[head + j])))
                }
            }
        }
        for t in 0..<tail {
            let i = x.count - tail + t
            let j = y.count - tail + t
            out.append(Line(kind: .same, old: i + 1, new: j + 1, text: display(left.lines[i])))
        }
        let finalChanged = left.terminated != right.terminated
        guard steps != nil else {
            let gap = Gap(old: (head + 1)..<(x.count - tail + 1), new: (head + 1)..<(y.count - tail + 1))
            return ArtifactTextDiff(outcome: .partial(gap), lines: out, finalNewlineChanged: finalChanged)
        }
        return ArtifactTextDiff(outcome: .changed, lines: out, finalNewlineChanged: finalChanged)
    }

    /// 변경 줄 주변 context줄을 묶는다. 사이의 같은 줄이 2×context 이하이면 한 헌크로 합친다.
    func hunks(context: Int = 3) -> [Hunk] {
        let reach = min(lines.count, max(0, context))
        var counted = 0
        var nextOld = 1
        var nextNew = 1
        var result: [Hunk] = []
        var i = 0
        while i < lines.count {
            guard lines[i].kind != .same else {
                i += 1
                continue
            }
            var last = i
            var j = i + 1
            while j < lines.count {
                if lines[j].kind != .same {
                    last = j
                } else if j - last > 2 * reach {
                    break
                }
                j += 1
            }
            let range = max(0, i - reach)..<min(lines.count, last + reach + 1)
            for line in lines[counted..<range.lowerBound] {
                if line.old != nil { nextOld += 1 }
                if line.new != nil { nextNew += 1 }
            }
            let oldStart = nextOld
            let newStart = nextNew
            let oldCount = lines[range].reduce(0) { $0 + ($1.old == nil ? 0 : 1) }
            let newCount = lines[range].reduce(0) { $0 + ($1.new == nil ? 0 : 1) }
            result.append(
                Hunk(lines: range, old: oldStart..<(oldStart + oldCount), new: newStart..<(newStart + newCount)))
            nextOld += oldCount
            nextNew += newCount
            counted = range.upperBound
            i = range.upperBound
        }
        return result
    }

    private static func split(_ bytes: [UInt8]) -> (lines: [ArraySlice<UInt8>], terminated: Bool)? {
        var lines: [ArraySlice<UInt8>] = []
        var start = 0
        for i in bytes.indices where bytes[i] == 0x0A {
            guard lines.count < maxLines else { return nil }
            lines.append(bytes[start..<i])
            start = i + 1
        }
        if start < bytes.count {
            guard lines.count < maxLines else { return nil }
            lines.append(bytes[start..<bytes.count])
        }
        return (lines, !bytes.isEmpty && start == bytes.count)
    }
    private static func display(_ line: ArraySlice<UInt8>) -> String {
        String(decoding: line.last == 0x0D ? line.dropLast() : line, as: UTF8.self)
    }
    /// Myers O((N+M)D). 편집 수가 limit을 넘으면 nil. 추적 메모리는 O(limit²).
    private static func myers(_ a: [Int], _ b: [Int], limit: Int) -> [Step]? {
        let n = a.count
        let m = b.count
        let top = min(n + m, min(1000, max(0, limit)))
        guard abs(n - m) <= top else { return nil }
        let offset = top + 1
        var v = [Int](repeating: 0, count: 2 * top + 3)
        var trace: [[Int]] = []
        for d in 0...top {
            trace.append(Array(v[(offset - d - 1)...(offset + d + 1)]))
            for k in stride(from: -d, through: d, by: 2) {
                var x: Int
                if k == -d || (k != d && v[offset + k - 1] < v[offset + k + 1]) {
                    x = v[offset + k + 1]
                } else {
                    x = v[offset + k - 1] + 1
                }
                var y = x - k
                while x < n && y < m && a[x] == b[y] {
                    x += 1
                    y += 1
                }
                v[offset + k] = x
                if x >= n && y >= m { return backtrack(trace, n, m) }
            }
        }
        return nil
    }
    private static func backtrack(_ trace: [[Int]], _ n: Int, _ m: Int) -> [Step]? {
        var x = n
        var y = m
        var steps: [Step] = []
        for d in stride(from: trace.count - 1, through: 0, by: -1) {
            let v = trace[d]
            let k = x - y
            guard k >= -d && k <= d else { return nil }
            let previous = (k == -d || (k != d && v[k - 1 + d + 1] < v[k + 1 + d + 1])) ? k + 1 : k - 1
            let px = v[previous + d + 1]
            let py = px - previous
            guard px >= 0, px <= n, py >= (d == 0 ? -1 : 0), py <= m else { return nil }
            while x > px && y > py {
                x -= 1
                y -= 1
                steps.append(.same(x, y))
            }
            if d > 0 {
                if x == px {
                    guard py < m else { return nil }
                    steps.append(.added(py))
                } else {
                    guard px < n else { return nil }
                    steps.append(.removed(px))
                }
            }
            x = px
            y = py
        }
        return steps.reversed()
    }
}
func compareLines(_ old: String, _ new: String) -> String {
    let diff = ArtifactTextDiff.compute(old: old, new: new)
    var lines = [String]()
    switch diff.outcome {
    case .identical: return tr("두 파일이 같습니다.")
    case .unavailable(let why): return why
    case .partial(let gap): lines.append(String(format: tr("일부만 비교 · 이전 %@ / 현재 %@ 구간 제외"), "\(gap.old)", "\(gap.new)"))
    case .changed: break
    }
    lines.append("+\(diff.added)  −\(diff.removed)")
    if diff.finalNewlineChanged { lines.append(tr("마지막 줄바꿈 변경")) }
    for hunk in diff.hunks(context: 2) {
        lines.append(hunk.header)
        for line in diff.lines[hunk.lines] {
            if lines.count > 1200 { return lines.joined(separator: "\n") + "\n… " + tr("표시 한도 초과") }
            let prefix = line.kind == .added ? "+ " : line.kind == .removed ? "− " : "  "
            lines.append(
                prefix + String(line.text.prefix(900))
                    + (line.text.utf8.count > 900 && line.text.count > 900 ? "…" : ""))
        }
    }
    return lines.joined(separator: "\n")
}
