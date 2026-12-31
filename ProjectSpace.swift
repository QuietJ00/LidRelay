import SwiftUI

struct SharedAsset: Decodable, Equatable, Identifiable {
    let id: String, name: String, bytes: Int
    var autoAttach: Bool? = nil
}
struct MemorySuggestion: Decodable, Identifiable {
    let id:String, text:String, sources:[String]
    var category:String?
}
struct ProjectDesign: Codable, Equatable {
    var template = "auto"
    var accent = "auto"
    var rules = ""
}
struct ProjectProfile: Decodable, Equatable {
    var design: ProjectDesign?
    var dismissed: [String]? = nil
    var version = "", instructions = "", memory = ""
    var assets: [SharedAsset] = []
}
enum ProjectTransport {
    struct Packet: Encodable {
        let format = "library"
        let design: ProjectDesign?
        let method: String, folderID: String, version: String, instructions: String, memory: String
        let dismissed: [String], keep: [String]
        let files: [Submission.Attachment]
    }
    static func exchange(_ key: String, _ save: ProjectProfile? = nil, _ urls: [URL] = [], originalsOnly: Bool = false) async throws
        -> ProjectProfile
    {
        try await Task.detached(priority: .userInitiated) {
            let p = save ?? ProjectProfile()
            let packet = Packet(
                design: p.design, method: save == nil ? "read" : (originalsOnly ? "store-originals" : "save"), folderID: key, version: p.version,
                instructions: p.instructions, memory: p.memory, dismissed: p.dismissed ?? [], keep: p.assets.map(\.id),
                files: try Submission.read(urls))
            var header = Data("MP2 ".utf8)
            header.append(try JSONEncoder().encode(packet))
            header.append(10)
            let (data, error) = fetch(
                "submit", body: header, upload: { pipe in for f in packet.files { try f.stream(pipe) } })
            guard let data else { throw Submission.Issue(detail: error ?? "연결을 확인하세요.") }
            if let receipt = try? JSONDecoder().decode(Submission.Receipt.self, from: data) {
                throw Submission.Issue(detail: receipt.message)
            }
            return try JSONDecoder().decode(ProjectProfile.self, from: data)
        }.value
    }
}
struct ProjectSpace: View {
    let folder: ProjectFolder
    @Environment(\.dismiss) private var dismiss
    @PanelState var profile = ProjectProfile()
    @PanelState var suggestions: [MemorySuggestion] = []
    @PanelState private var design = ProjectDesign()
    @PanelState private var loaded: ProjectProfile?
    private var edited: Bool {
        guard let loaded else { return false }
        return profile != loaded || design != (loaded.design ?? ProjectDesign()) || !uploads.isEmpty
    }
    @PanelState private var query = ""
    @PanelState private var autoAttach = true
    @PanelState private var uploads: [URL] = []
    @PanelState var section = 0
    @PanelState private var issue = ""
    @PanelState var ready = false
    @PanelState private var busy = false
    private func pick() {
        let p = NSOpenPanel()
        p.allowsMultipleSelection = true
        p.canChooseDirectories = false
        guard p.runModal() == .OK else { return }
        let added = p.urls.filter { !uploads.contains($0) }
        guard profile.assets.count + uploads.count + added.count <= 128 else {
            issue = tr("프로젝트 자료는 최대 128개입니다.")
            return
        }
        if autoAttach && profile.assets.filter({ $0.autoAttach != false }).count + uploads.count + added.count > 64 {
            issue = tr("자동 첨부는 64개까지입니다. 자동 첨부를 끄면 원본을 보관할 수 있습니다.")
            return
        }
        uploads.append(contentsOf: added)
        issue = ""
    }
    private func editor(_ title: String, _ text: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(tr(title)).font(.callout).foregroundStyle(.secondary)
            TextEditor(text: text).font(.body).scrollContentBackground(.hidden).padding(7).frame(minHeight: 105)
                .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 9))
        }
    }
    private func row(_ title: String, _ tag: String, remove: @escaping () -> Void) -> some View {
        HStack(spacing: 8) {
            Image(systemName: "doc").foregroundStyle(.secondary)
            Text(title).lineLimit(1).truncationMode(.middle).help(title)
            Spacer()
            Text(tr(tag)).font(.caption).foregroundStyle(.secondary)
            Button(action: remove) { Image(systemName: "xmark").frame(width: 23, height: 23) }.buttonStyle(.plain)
                .named("목록에서 빼기")
        }
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Label(folder.name, systemImage: "folder").font(.headline).lineLimit(1)
            Picker("프로젝트 설정", selection: $section) {
                Text("지침").tag(0)
                Text("공용 자료").tag(1)
                Text("기억").tag(2)
                if profile.design != nil { Text("디자인").tag(3) }
            }.pickerStyle(.segmented).labelsHidden()
            VStack(alignment: .leading, spacing: 10) {
                if section == 0 {
                    editor("작업 지침", $profile.instructions)
                } else if section == 3 {
                    ProjectDesignForm(design: $design)
                } else if section == 1 {
                    HStack {
                        Toggle("추가할 파일을 새 대화에 자동 첨부", isOn: $autoAttach)
                        Spacer()
                        if profile.assets.count > 4 || !query.isEmpty {
                            TextField("자료 검색", text: $query).frame(maxWidth: 160)
                        }
                    }
                    ScrollView {
                        VStack(spacing: 5) {
                            ForEach(profile.assets.filter { query.isEmpty || $0.name.localizedCaseInsensitiveContains(query) }) { a in
                                row(
                                    a.name,
                                    (a.autoAttach == false ? tr("원본 보관") + " · " : "") + ByteCountFormatter.string(fromByteCount: Int64(a.bytes), countStyle: .file)
                                ) { profile.assets.removeAll { $0.id == a.id } }
                            }
                            ForEach(uploads, id: \.self) { u in
                                row(u.lastPathComponent, "추가 예정") { uploads.removeAll { $0 == u } }
                            }
                        }
                    }
                    Button(action: pick) { Label("자료 선택", systemImage: "plus") }.disabled(
                        profile.assets.count + uploads.count >= 128)
                } else {
                    editor("다음 요청에서 참고할 확정 사항", $profile.memory)
                    if !suggestions.isEmpty {
                        Text("기억 후보").help("기억 후보 · 검토하고 추가한 항목만 저장됩니다").font(.caption).foregroundStyle(.secondary)
                        ScrollView {
                            VStack(alignment:.leading, spacing:8) {
                                ForEach(suggestions) { item in
                                    HStack(spacing:8) {
                                        VStack(alignment:.leading,spacing:3) {
                                            Text(item.text).fixedSize(horizontal:false,vertical:true)
                                            Text(item.category == nil ? String(format: tr("사용자 요청 %d건"), item.sources.count) : tr("작업 기록 · ") + String((item.sources.first ?? "").suffix(6))).font(.caption).foregroundStyle(.secondary)
                                                .help(item.sources.joined(separator:"\n"))
                                        }
                                        Spacer()
                                        Button {
                                            profile.memory += (profile.memory.isEmpty ? "" : "\n") + item.text
                                            suggestions.removeAll { $0.id == item.id }
                                        } label: { Image(systemName:"plus.circle").frame(width:22,height:22) }.named("기억에 추가")
                                        Button {
                                            profile.dismissed = Array(((profile.dismissed ?? []) + [item.id]).suffix(128))
                                            suggestions.removeAll { $0.id == item.id }
                                        } label: { Image(systemName:"xmark").frame(width:22,height:22) }.named("다시 제안하지 않기")
                                    }.buttonStyle(.plain)
                                }
                            }
                        }.padding(.trailing, 14).frame(maxHeight: 130)
                    }
                }
            }.frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading).disabled(!ready || busy)
            Divider()
            HStack {
                if busy { ProgressView().controlSize(.small) }
                Text(
                    issue.isEmpty
                        ? (section == 3 ? "\(design.rules.utf8.count) / 2,000 B" : section == 1
                            ? "\(profile.assets.count+uploads.count) / 128"
                            : "\((profile.memory+profile.instructions).utf8.count) / 16,000 B") : tr(issue)
                )
                .font(.caption).foregroundStyle(issue.isEmpty ? Color.secondary : .orange).lineLimit(3).help(tr(issue))
                Spacer()
                Button("취소") { if discardConfirmed(edited) { dismiss() } }.keyboardShortcut(.cancelAction).disabled(busy && ready)
                Button("저장") {
                    busy = true
                    Task {
                        do {
                            if profile.design != nil { profile.design = design }
                            _ = try await ProjectTransport.exchange(folder.id, profile, uploads, originalsOnly: !autoAttach)
                            dismiss()
                        } catch {
                            issue = error.localizedDescription
                            busy = false
                        }
                    }
                }.keyboardShortcut(.defaultAction).disabled(!ready || busy || design.rules.utf8.count > 2000)
            }
        }.padding(20).frame(width: 462, height: 408).interactiveDismissDisabled(busy || edited)
            .task {
                guard !ready else { return }
                busy = true
                do {
                    profile = try await ProjectTransport.exchange(folder.id)
                    design = profile.design ?? ProjectDesign()
                    loaded = profile
                    ready = true
                    busy = false
                    let candidates = try? await libraryCall(["action": "suggest", "folder": folder.id])
                    suggestions = (candidates?.suggestions ?? []).filter { !profile.memory.contains($0.text) && !(profile.dismissed ?? []).contains($0.id) }
                } catch {
                    issue = error.localizedDescription
                    busy = false
                }
            }
    }
}

private struct ProjectDesignForm: View {
    @Binding var design: ProjectDesign
    private let accents = [("자동","auto"), ("파랑","#2563EB"), ("청록","#0F766E"),
                           ("보라","#7C3AED"), ("황토","#B45309"), ("흑연","#374151")]
    var body: some View {
        Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 12) {
            GridRow {
                Text("템플릿")
                Picker("템플릿", selection: $design.template) {
                    Text("자동").tag("auto")
                    Text("편집물").tag("editorial")
                    Text("기술 문서").tag("technical")
                    Text("발표").tag("presentation")
                }.labelsHidden().pickerStyle(.segmented)
            }
            GridRow {
                Text("강조 색상")
                HStack(spacing: 8) {
                    ForEach(accents, id: \.1) { name, hex in
                        Button { design.accent = hex } label: {
                            ZStack {
                                if let rgb = Int(hex.dropFirst(), radix: 16) {
                                    Circle().fill(Color(red: Double(rgb >> 16)/255, green: Double(rgb >> 8 & 255)/255,
                                                        blue: Double(rgb & 255)/255)).frame(width: 18, height: 18)
                                } else {
                                    Image(systemName: "circle.lefthalf.filled").font(.system(size: 17))
                                }
                                if design.accent == hex { Circle().stroke(Color.primary, lineWidth: 1.5) }
                            }.frame(width: 26, height: 26).contentShape(Circle())
                        }.buttonStyle(.plain).help(tr(name)).accessibilityLabel(tr(name))
                            .accessibilityAddTraits(design.accent == hex ? .isSelected : [])
                    }
                }
            }
        }
        HStack {
            Text("디자인 지침").font(.callout).foregroundStyle(.secondary)
            Spacer()
            Button("초기화") { design = ProjectDesign() }.controlSize(.small)
                .disabled(design == ProjectDesign())
        }
        TextEditor(text: $design.rules).font(.body).scrollContentBackground(.hidden)
            .padding(7).background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 9))
            .accessibilityLabel("디자인 지침")
    }
}
