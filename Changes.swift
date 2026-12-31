import CryptoKit
import SwiftUI

struct FilePatch: Identifiable {
  let id: String, before: Data?, after: Data
  var sections: [ArtifactTextDiff.Hunk] = []
  var labels: [String] = []
  var selected = Set<Int>()
  var enabled = false
  init(_ name: String, _ base: Data?, _ result: Data) {
    id = name
    before = base
    after = result
    guard let base, max(base.count, result.count) <= 2_097_152,
      !base.contains(0), !result.contains(0),
      let a = String(data: base, encoding: .utf8), let b = String(data: result, encoding: .utf8)
    else { return }
    let diff = ArtifactTextDiff.compute(old: a, new: b)
    guard diff.outcome == .changed, !diff.finalNewlineChanged else { return }
    sections = diff.hunks(context: 0)
    labels = sections.map { part in
      part.header + "\n"
        + diff.lines[part.lines].prefix(12).map {
          ($0.kind == .added ? "+ " : "− ") + String($0.text.prefix(160))
        }.joined(separator: "\n")
    }
    selected = Set(sections.indices)
  }
  func output() -> Data {
    guard let before, !sections.isEmpty, selected.count != sections.count else { return after }
    func lines(_ data: Data) -> [Data] {
      var start = data.startIndex
      var result = [Data]()
      for i in data.indices where data[i] == 10 {
        result.append(data[start..<i])
        start = i + 1
      }
      if start < data.endIndex { result.append(data[start...]) }
      return result
    }
    var left = lines(before)
    let right = lines(after)
    for i in selected.sorted(by: >) {
      let h = sections[i]
      left.replaceSubrange(
        (h.old.lowerBound - 1)..<(h.old.upperBound - 1),
        with: right[(h.new.lowerBound - 1)..<(h.new.upperBound - 1)])
    }
    // Line ends are put back here. A last line without one must not run into a line that follows it now.
    var text = Data(left.joined(separator: [10]))
    if before.last == 10, !left.isEmpty { text.append(10) }
    return text
  }
}

enum ApplyChanges {
  struct Conflict: LocalizedError {
    let name: String
    var errorDescription: String? { tr("파일이 변경됐거나 안전하게 적용할 수 없습니다. ") + tr(name) }
  }
  struct Entry: Codable {
    let name: String, old: String?, new: String, mode: Int
  }
  struct Record: Codable {
    let root: URL, entries: [Entry]
    var restored: Set<Int>? = nil
    var pending: Set<Int> { Set(entries.indices).subtracting(restored ?? []) }
  }
  static let manager = FileManager.default
  static let lock = NSLock()
  static func digest(_ bytes: Data) -> String {
    SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
  }
  static func store(_ run: String) -> URL {
    DraftShelf.root.appendingPathComponent("Undo").appendingPathComponent(digest(Data(run.utf8)))
  }
  static func inspect(_ root: URL, _ name: String, create: Bool = false) throws -> (URL, Data?, Int)
  {
    let parts = name.components(separatedBy: "/")
    guard root.resolvingSymlinksInPath().path == root.path,
      parts.allSatisfy({
        !$0.isEmpty && !$0.hasPrefix(".") && !$0.contains(":") && !$0.contains("\\")
          && !$0.utf8.contains(0)
      })
    else { throw Conflict(name: name) }
    var path = root
    for (index, part) in parts.enumerated() {
      path.appendPathComponent(part)
      var st = stat()
      let last = index == parts.count - 1
      if lstat(path.path, &st) != 0 {
        guard errno == ENOENT else { throw Conflict(name: name) }
        if create && !last {
          try manager.createDirectory(at: path, withIntermediateDirectories: false)
        }
        continue
      }
      if last {
        guard st.st_mode & S_IFMT == S_IFREG, st.st_nlink == 1, st.st_size <= 32 * 1024 * 1024
        else { throw Conflict(name: name) }
        return (path, try Data(contentsOf: path), Int(st.st_mode & 0o777))
      }
      guard st.st_mode & S_IFMT == S_IFDIR else { throw Conflict(name: name) }
    }
    return (path, nil, 0o600)
  }
  static func prepare(_ item: RevisionItem, root: URL) throws -> ([FilePatch], [String]) {
    let tmp = manager.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    try manager.createDirectory(
      at: tmp, withIntermediateDirectories: false, attributes: [.posixPermissions: 0o700])
    defer { try? manager.removeItem(at: tmp) }
    var patches = [FilePatch]()
    var skipped = [String]()
    var total = 0
    for (i, file) in item.files.enumerated() {
      guard file.bytes >= 0, file.bytes <= 32 * 1024 * 1024, total + file.bytes <= 64 * 1024 * 1024,
        let (_, base, _) = try? inspect(root, file.name),
        base == nil || base.map(digest) == file.baseSHA
      else {
        skipped.append(file.name)
        continue
      }
      total += file.bytes + (base?.count ?? 0)
      let url = try ResultTransfer.download(file, runID: item.ref.run, index: i, destination: tmp)
      var patch = FilePatch(file.name, base, try Data(contentsOf: url))
      patch.enabled = i == item.index
      patches.append(patch)
    }
    return (patches, skipped)
  }
  static func write(_ data: Data?, to url: URL, mode: Int, exists: Bool) throws {
    if let data {
      try data.write(to: url, options: exists ? .atomic : .withoutOverwriting)
      try manager.setAttributes([.posixPermissions: mode], ofItemAtPath: url.path)
    } else {
      try manager.removeItem(at: url)
    }
  }
  static func apply(_ patches: [FilePatch], root: URL, run: String) throws {
    lock.lock()
    defer { lock.unlock() }
    var names = Set<String>()
    var entries = [Entry]()
    var results = [Data]()
    for patch in patches where patch.enabled {
      let (_, current, mode) = try inspect(root, patch.id)
      guard current == patch.before, names.insert(patch.id.lowercased()).inserted else {
        throw Conflict(name: patch.id)
      }
      let data = patch.output()
      if current == data { continue }
      entries.append(Entry(name: patch.id, old: current.map(digest), new: digest(data), mode: mode))
      results.append(data)
    }
    guard !entries.isEmpty else { throw Conflict(name: "변경사항 없음") }
    let dir = store(run).appendingPathComponent(UUID().uuidString)
    try manager.createDirectory(
      at: dir, withIntermediateDirectories: true, attributes: [.posixPermissions: 0o700])
    for (i, e) in entries.enumerated() {
      let (_, base, _) = try inspect(root, e.name)
      guard base.map(digest) == e.old else { throw Conflict(name: e.name) }
      try base?.write(to: dir.appendingPathComponent(String(i)), options: .withoutOverwriting)
    }
    let record = Record(root: root, entries: entries)
    try JSONEncoder().encode(record).write(
      to: dir.appendingPathComponent("record"), options: .atomic)
    var written = 0
    do {
      for (i, e) in entries.enumerated() {
        let (path, base, _) = try inspect(root, e.name, create: true)
        guard base.map(digest) == e.old else { throw Conflict(name: e.name) }
        do { try write(results[i], to: path, mode: e.mode, exists: base != nil) } catch {
          if (try? inspect(root, e.name).1.map(digest)) == e.new { written += 1 }
          throw error
        }
        written += 1
      }
    } catch {
      let partial = Record(root: root, entries: Array(entries.prefix(written)))
      try JSONEncoder().encode(partial).write(
        to: dir.appendingPathComponent("record"), options: .atomic)
      try restore(dir, partial)
      throw error
    }
  }
  static func latest(_ run: String) throws -> (URL, Record) {
    let paths = try manager.contentsOfDirectory(
      at: store(run), includingPropertiesForKeys: [.creationDateKey])
    func time(_ url: URL) -> Date {
      (try? url.resourceValues(forKeys: [.creationDateKey]).creationDate) ?? .distantPast
    }
    for dir in paths.sorted(by: { time($0) > time($1) }) {
      let path = dir.appendingPathComponent("record")
      if manager.fileExists(atPath: path.path) {
        return (dir, try JSONDecoder().decode(Record.self, from: Data(contentsOf: path)))
      }
    }
    throw Conflict(name: "복구 기록 없음")
  }
  static func restore(_ dir: URL, _ record: Record, selected: Set<Int>? = nil) throws {
    let indices = selected ?? record.pending
    guard selected == nil || !indices.isEmpty, indices.isSubset(of: record.pending) else {
      throw Conflict(name: "복구 기록 변경")
    }
    var originals = [Data?](repeating: nil, count: record.entries.count)
    for (i, e) in record.entries.enumerated() where indices.contains(i) {
      let (_, current, _) = try inspect(record.root, e.name)
      let old = e.old == nil ? nil : try Data(contentsOf: dir.appendingPathComponent(String(i)))
      guard old.map(digest) == e.old, current == old || current.map(digest) == e.new else {
        throw Conflict(name: e.name)
      }
      originals[i] = old
    }
    for (i, e) in record.entries.enumerated().reversed() where indices.contains(i) {
      let (url, current, _) = try inspect(record.root, e.name)
      if current == originals[i] { continue }
      guard current.map(digest) == e.new else { throw Conflict(name: e.name) }
      try write(originals[i], to: url, mode: e.mode, exists: true)
    }
    if indices != record.pending {
      var updated = record
      updated.restored = (record.restored ?? []).union(indices)
      try JSONEncoder().encode(updated).write(to: dir.appendingPathComponent("record"), options: .atomic)
      return
    }
    try manager.moveItem(
      at: dir.appendingPathComponent("record"), to: dir.appendingPathComponent("restored"))
  }
  static func undo(_ run: String, expected: URL, selected: Set<Int>) throws {
    lock.lock()
    defer { lock.unlock() }
    let (dir, record) = try latest(run)
    guard dir == expected else { throw Conflict(name: "복구 기록 변경") }
    try restore(dir, record, selected: selected)
  }
}

struct ChangeSheet: View {
  let item: RevisionItem
  let root: URL
  @Environment(\.dismiss) var dismiss
  @PanelState private var patches: [FilePatch] = []
  @PanelState private var message = "변경사항 확인 중…"
  @PanelState private var busy = false
  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("변경사항 적용").font(.headline)
      Text(root.path).font(.caption).foregroundStyle(.secondary).lineLimit(1).truncationMode(
        .middle)
      Divider()
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 10) {
          ForEach($patches) { $patch in
            Toggle(
              patch.id + (patch.before == nil ? tr(" · 새 파일") : patch.labels.isEmpty ? tr(" · 전체") : ""),
              isOn: $patch.enabled)
            if patch.enabled {
              ForEach(patch.labels.indices, id: \.self) { i in
                Toggle(
                  isOn: Binding(
                    get: { patch.selected.contains(i) },
                    set: { value in
                      if value { patch.selected.insert(i) } else { patch.selected.remove(i) }
                    })
                ) {
                  Text(patch.labels[i]).font(.system(size: 11, design: .monospaced)).textSelection(
                    .enabled)
                }.padding(.leading, 20)
              }
            }
          }
        }.frame(maxWidth: .infinity, alignment: .leading)
      }
      Divider()
      HStack {
        Text(tr(message)).font(.caption).foregroundStyle(.secondary).lineLimit(3).help(tr(message))
        Spacer()
        Button("취소") { dismiss() }.keyboardShortcut(.cancelAction)
        Button("선택 적용") {
          busy = true
          let chosen = patches
          let destination = root
          let run = item.ref.run
          Task {
            do {
              try await Task.detached {
                try ApplyChanges.apply(chosen, root: destination, run: run)
              }.value
              dismiss()
            } catch {
              busy = false
              message = error.localizedDescription
            }
          }
        }.buttonStyle(.borderedProminent).disabled(
          !patches.contains { $0.enabled && ($0.sections.isEmpty || !$0.selected.isEmpty) })
      }
    }.disabled(busy).padding(20).frame(width: 510, height: 410).interactiveDismissDisabled(busy)
      .task {
        let version = item
        let destination = root
        do {
          let (files, skipped) = try await Task.detached {
            try ApplyChanges.prepare(version, root: destination)
          }.value
          patches = files
          message =
            skipped.isEmpty
            ? "적용 전 사본을 맥북에 보관합니다." : tr("충돌 또는 용량 초과로 제외 · ") + skipped.joined(separator: ", ")
        } catch { message = error.localizedDescription }
      }
  }
}

struct RestorePlan: Identifiable {
  let id: URL, run: String, record: ApplyChanges.Record
}

struct RestoreSheet: View {
  let plan: RestorePlan
  @PanelState private var selected: Set<Int>
  @PanelState private var busy = false
  @PanelState private var errorText = ""
  @Environment(\.dismiss) private var dismiss
  init(plan: RestorePlan) {
    self.plan = plan
    _selected = PanelState(initialValue: plan.record.pending)
  }
  var body: some View {
    VStack(alignment: .leading, spacing: 12) {
      Text("변경사항 되돌리기").font(.headline)
      Text(verbatim: plan.record.root.path).foregroundStyle(.secondary)
        .lineLimit(1).truncationMode(.middle).help(plan.record.root.path)
      Divider()
      ScrollView {
        LazyVStack(alignment: .leading, spacing: 10) {
          ForEach(plan.record.pending.sorted(), id: \.self) { index in
            let entry = plan.record.entries[index]
            Toggle(isOn: Binding(get: { selected.contains(index) }, set: { on in
              if on { selected.insert(index) } else { selected.remove(index) }
            })) {
              HStack {
                Text(verbatim: entry.name).lineLimit(1).truncationMode(.middle).help(entry.name)
                Spacer()
                if entry.old == nil { Text("새 파일 삭제").foregroundStyle(.red).font(.caption) }
              }
            }
          }
        }.padding(.trailing, 16).padding(.vertical, 4)
      }.frame(height: min(CGFloat(plan.record.pending.count) * 32 + 8, 240))
      if !errorText.isEmpty { Text(tr(errorText)).foregroundStyle(.red).lineLimit(3) }
      HStack {
        Text("\(selected.count) / \(plan.record.pending.count)").monospacedDigit().foregroundStyle(.secondary)
        Spacer()
        Button("취소") { dismiss() }.keyboardShortcut(.cancelAction)
        Button("되돌리기", role: .destructive) {
          busy = true
          let ids = selected, run = plan.run, dir = plan.id
          Task {
            do {
              try await Task.detached { try ApplyChanges.undo(run, expected: dir, selected: ids) }.value
              dismiss()
            } catch { errorText = error.localizedDescription }
            busy = false
          }
        }.disabled(selected.isEmpty)
      }
    }.padding(18).frame(width: 460).disabled(busy).interactiveDismissDisabled(busy)
  }
}

struct ChangeMenu: View {
  @PanelState private var rollback: RestorePlan?
  let item: RevisionItem
  @PanelState private var root: URL?
  @PanelState private var issue = ""
  var body: some View {
    Menu {
      Button("변경사항 적용…") {
        let panel = NSOpenPanel()
        panel.canChooseDirectories = true
        panel.canChooseFiles = false
        panel.prompt = tr("폴더 선택")
        if panel.runModal() == .OK { root = panel.url?.resolvingSymlinksInPath() }
      }
      Button("최근 적용 되돌리기…") {
        let run = item.ref.run
        do {
          let (dir, record) = try ApplyChanges.latest(run)
          rollback = RestorePlan(id: dir, run: run, record: record)
        } catch { issue = "이 작업에서 되돌릴 적용 기록이 없습니다." }
      }
    } label: {
      Image(systemName: "ellipsis").frame(width: 20, height: 24)
    }
    .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize().help("변경사항 적용 및 되돌리기")
    .sheet(isPresented: Binding(get: { root != nil }, set: { if !$0 { root = nil } })) {
      if let root { ChangeSheet(item: item, root: root) }
    }
    .sheet(item: $rollback) { RestoreSheet(plan: $0) }
    .alert("변경사항", isPresented: Binding(get: { !issue.isEmpty }, set: { if !$0 { issue = "" } })) {
      Button("확인") {}
    } message: {
      Text(tr(issue))
    }
  }
}
