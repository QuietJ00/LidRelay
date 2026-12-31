import SwiftUI

struct Schedule: Decodable, Equatable, Identifiable {
    struct Last: Decodable, Equatable { let at: Double, state: String, detail: String?, run: String? }
    let id: String, text: String, profile: String, kind: String
    var time: String? = nil, at: String? = nil
    var days: [Int]? = nil, every: Int? = nil
    var next: Double? = nil
    /// Offsets at those times. They differ from today's after a clock change.
    var nextOffset: Int? = nil, lastOffset: Int? = nil
    var enabled: Bool? = nil, resume: Bool? = nil
    var folder: String? = nil, thread: String? = nil
    var solo: SoloChoice? = nil
    var last: Last? = nil

    static var locale: Locale { Locale(identifier: Bundle.main.preferredLocalizations.first ?? "ko") }
    static func dayName(_ day: Int) -> String {
        var calendar = Calendar(identifier: .gregorian)
        calendar.locale = locale
        return calendar.shortStandaloneWeekdaySymbols[day % 7]
    }
    /// Times belong to the execution Mac, which may be in another time zone.
    static func moment(_ seconds: Double, offset: Int) -> String {
        let format = DateFormatter()
        format.locale = locale
        format.timeZone = TimeZone(secondsFromGMT: offset)
        format.setLocalizedDateFormatFromTemplate("MMMdEEEHHmm")
        return format.string(from: Date(timeIntervalSince1970: seconds))
    }
    var rhythm: String {
        switch kind {
        case "hours": return String(format: tr("%d시간마다"), every ?? 1)
        case "once": return tr("한 번")
        default:
            let days = Set(days ?? [])
            let name = days.count == 7 ? tr("매일") : days == [1, 2, 3, 4, 5] ? tr("평일")
                : days.sorted().map(Self.dayName).joined(separator: "·")
            return name + " " + (time ?? "")
        }
    }
}

/// What the editor changes. The runner checks it again and works out the next time.
struct ScheduleRule: Equatable {
    var id = "", text = "", profile = "balanced"
    var solo: SoloChoice? = nil
    var resume = false
    var folder = "", thread = ""
    /// daily, weekdays, days, hours or once
    var rhythm = "daily"
    var days: Set<Int> = [1]
    var every = 6
    var date = Calendar.current.date(bySettingHour: 9, minute: 0, second: 0, of: Date().addingTimeInterval(86400)) ?? Date()

    private static func clock(_ format: String) -> DateFormatter {
        let value = DateFormatter()
        value.locale = Locale(identifier: "en_US_POSIX")
        value.calendar = Calendar(identifier: .gregorian)
        value.dateFormat = format
        return value
    }
    init() {}
    init(_ s: Schedule) {
        id = s.id
        text = s.text
        profile = s.profile
        solo = s.solo
        resume = s.resume == true
        folder = s.folder ?? ""
        thread = s.thread ?? ""
        days = Set(s.days ?? [1])
        every = s.every ?? 6
        rhythm = s.kind != "days" ? s.kind : days.count == 7 ? "daily" : days == [1, 2, 3, 4, 5] ? "weekdays" : "days"
        if let time = s.time, let value = Self.clock("HH:mm").date(from: time) { date = value }
        if let at = s.at, let value = Self.clock("yyyy-MM-dd'T'HH:mm").date(from: at) { date = value }
    }
    func json() throws -> String {
        struct Wire: Encodable {
            let text, profile, kind, folder, thread: String
            let resume: Bool
            let solo: SoloChoice?
            let time, at: String?
            let days: [Int]?
            let every: Int?
        }
        let timed = ["daily", "weekdays", "days"].contains(rhythm)
        let chosen = rhythm == "daily" ? Array(1...7) : rhythm == "weekdays" ? Array(1...5) : days.sorted()
        let wire = Wire(text: text, profile: profile, kind: timed ? "days" : rhythm, folder: thread.isEmpty ? folder : "",
                        thread: thread, resume: resume, solo: solo,
                        time: timed ? Self.clock("HH:mm").string(from: date) : nil,
                        at: rhythm == "once" ? Self.clock("yyyy-MM-dd'T'HH:mm").string(from: date) : nil,
                        days: timed ? chosen : nil, every: rhythm == "hours" ? every : nil)
        return String(decoding: try JSONEncoder().encode(wire), as: UTF8.self)
    }
    private var bytes: Int { text.trimmingCharacters(in: .whitespacesAndNewlines).utf8.count }
    var tooLong: Bool { bytes > 12000 }
    var valid: Bool {
        (1...12000).contains(bytes) && (rhythm != "days" || !days.isEmpty)
    }
}

@MainActor final class Schedules: ObservableObject {
    static let shared = Schedules()
    @Published private(set) var items: [Schedule]?
    @Published private(set) var background = true
    @Published private(set) var offset = TimeZone.current.secondsFromGMT()
    @Published private(set) var busy = false
    @Published var error = ""

    func take(_ reply: LibraryReply) {
        guard let rows = reply.schedules else {
            error = tr("실행 Mac의 실행기를 업데이트하면 예약을 사용할 수 있습니다.")
            return
        }
        items = rows
        background = reply.background ?? true
        offset = reply.offset ?? offset
        error = ""
    }
    @discardableResult func call(_ action: String, _ item: String = "", rule: String? = nil) async -> Bool {
        guard !busy else { return false }
        busy = true
        defer { busy = false }
        var fields = ["action": action, "item": item]
        if let rule { fields["rule"] = rule }
        do {
            take(try await libraryCall(fields))
            return error.isEmpty
        } catch {
            // A runner from before 16.3 answers that it does not know the request.
            let old = error.localizedDescription == "알 수 없는 요청입니다."
            self.error = old ? tr("실행 Mac의 실행기를 업데이트하면 예약을 사용할 수 있습니다.") : tr(error.localizedDescription)
            return false
        }
    }
}

struct ScheduleEditor: View {
    @PanelState var rule: ScheduleRule
    let folders: [ProjectFolder]
    /// The open conversation, offered as a place to continue.
    let thread: String, threadTitle: String
    let otherZone: Bool, busy: Bool, error: String
    let cancel: () -> Void
    let save: (ScheduleRule) -> Void
    @ObservedObject private var catalog = SoloCatalog.shared

    private var place: Binding<String> {
        Binding(get: { rule.thread.isEmpty ? "folder:" + rule.folder : "thread:" + rule.thread }, set: { value in
            if value.hasPrefix("thread:") { rule.thread = String(value.dropFirst(7)) } else {
                rule.thread = ""
                rule.folder = String(value.dropFirst(7))
            }
        })
    }
    private var places: [(String, String)] {
        var list = [("folder:", tr("일반 · 매번 새 대화"))]
        list += folders.map { ("folder:" + $0.id, String(format: tr("%@ · 매번 새 대화"), $0.name)) }
        if !thread.isEmpty { list.append(("thread:" + thread, String(format: tr("이 대화에 이어서 · %@"), threadTitle))) }
        if !rule.thread.isEmpty, rule.thread != thread { list.append(("thread:" + rule.thread, tr("기존 대화에 이어서"))) }
        return list
    }
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(rule.id.isEmpty ? "새 예약" : "예약 편집").font(.headline)
            TextEditor(text: $rule.text).font(.system(size: 13)).scrollContentBackground(.hidden)
                .padding(7).frame(height: 96)
                .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: 8))
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.14)))
                .accessibilityLabel("예약할 요청")
            if rule.tooLong { Text("예약할 요청은 12KB까지 입력할 수 있습니다.").font(.caption).foregroundStyle(.orange) }
            Grid(alignment: .leading, horizontalSpacing: 14, verticalSpacing: 11) {
                GridRow {
                    Text("반복")
                    HStack(spacing: 10) {
                        PipelinePopup(tr("반복"), $rule.rhythm, [("daily", tr("매일")), ("weekdays", tr("평일")), ("days", tr("요일 선택")),
                                                              ("hours", tr("시간 간격")), ("once", tr("한 번"))]).frame(width: 130)
                        if rule.rhythm == "hours" {
                            PipelinePopup(tr("시간 간격"), Binding(get: { String(rule.every) }, set: { rule.every = Int($0) ?? 6 }),
                                          [1, 2, 3, 4, 6, 8, 12, 24].map { (String($0), String(format: tr("%d시간마다"), $0)) }).frame(width: 130)
                        } else {
                            DatePicker("시각", selection: $rule.date,
                                       displayedComponents: rule.rhythm == "once" ? [.date, .hourAndMinute] : [.hourAndMinute])
                                .labelsHidden().fixedSize()
                        }
                        Spacer(minLength: 0)
                    }
                }
                if rule.rhythm == "days" {
                    GridRow {
                        Text("요일")
                        HStack(spacing: 5) {
                            ForEach(1...7, id: \.self) { day in
                                let on = rule.days.contains(day)
                                Button { if on { rule.days.remove(day) } else { rule.days.insert(day) } } label: {
                                    Text(verbatim: Schedule.dayName(day)).frame(width: 38, height: 26)
                                        .background(on ? Color.accentColor.opacity(0.2) : Color.primary.opacity(0.05),
                                                    in: RoundedRectangle(cornerRadius: 6)).contentShape(Rectangle())
                                }.buttonStyle(.plain).accessibilityAddTraits(on ? .isSelected : [])
                            }
                        }
                    }
                }
                GridRow {
                    Text("위치")
                    PipelinePopup(tr("위치"), place, places).frame(maxWidth: .infinity)
                }
                GridRow {
                    Text("실행 방식")
                    HStack(spacing: 10) {
                        ModeSelector(catalog: catalog, choice: $rule.solo).frame(maxWidth: .infinity)
                        if rule.solo == nil {
                            PipelinePopup(tr("프로필"), $rule.profile, ExecutionPicker.profiles.map { ($0.0, tr($0.1)) }).frame(width: 110)
                        }
                    }
                }
            }
            if rule.solo != nil { SoloFields(catalog: catalog, choice: $rule.solo) }
            Toggle("사용량이 부족하면 초기화된 뒤 이어서 실행", isOn: $rule.resume)
            VStack(alignment: .leading, spacing: 4) {
                if otherZone { Text("시각은 실행 Mac의 시간대를 따릅니다.").foregroundStyle(.orange) }
                Text("실행할 때마다 AI 사용량이 듭니다. 승인이 필요한 작업은 직접 승인할 때까지 기다립니다.")
            }.font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            if !error.isEmpty { Text(verbatim: tr(error)).font(.callout).foregroundStyle(.orange).lineLimit(3) }
            HStack {
                Spacer()
                Button("취소", action: cancel).keyboardShortcut(.cancelAction)
                Button("저장") { save(rule) }.keyboardShortcut(.defaultAction).disabled(!rule.valid || busy)
            }
        }.task { await catalog.load() }
    }
}

struct ScheduleList: View {
    let items: [Schedule], offset: Int, busy: Bool
    let folderName: (String) -> String
    let act: (String, Schedule) -> Void

    private func status(_ s: Schedule) -> (String, Bool)? {
        guard let last = s.last else { return nil }
        let time = Schedule.moment(last.at, offset: s.lastOffset ?? offset)
        if last.state == "sent" { return (String(format: tr("최근 실행 %@"), time), false) }
        return (time + " · " + tr(last.detail ?? "접수 상태를 확인하세요."), true)
    }
    private func row(_ s: Schedule) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Toggle("예약 사용", isOn: Binding(get: { s.enabled == true }, set: { act($0 ? "scheduleResume" : "schedulePause", s) }))
                .toggleStyle(.switch).controlSize(.mini).labelsHidden().padding(.top, 2).disabled(busy)
                .accessibilityLabel(Text(verbatim: RequestTemplates.title(s.text)))
            VStack(alignment: .leading, spacing: 3) {
                Text(verbatim: RequestTemplates.title(s.text)).fontWeight(.medium).lineLimit(1)
                Text(verbatim: [s.rhythm, s.thread != nil ? tr("대화에 이어서") : folderName(s.folder ?? ""),
                                s.solo.map { SoloChoice.label($0.provider) }].compactMap { $0 }.joined(separator: " · "))
                    .foregroundStyle(.secondary).lineLimit(1)
                if s.enabled == true, let next = s.next {
                    Text(verbatim: String(format: tr("다음 %@"), Schedule.moment(next, offset: s.nextOffset ?? offset))).foregroundStyle(.secondary)
                }
                if let (text, warning) = status(s) {
                    Text(verbatim: text).foregroundStyle(warning ? Color.orange : Color.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }.font(.system(size: 12)).frame(maxWidth: .infinity, alignment: .leading)
            HStack(spacing: 4) {
                if s.last?.run != nil {
                    Button { act("open", s) } label: { Image(systemName: "arrow.up.forward.square").frame(width: 24, height: 24) }
                        .named("최근 결과 열기")
                }
                Button { act("edit", s) } label: { Image(systemName: "pencil").frame(width: 24, height: 24) }.named("예약 편집")
                Menu {
                    Button("지금 실행") { act("scheduleRun", s) }
                    Divider()
                    Button("예약 삭제", role: .destructive) { act("scheduleRemove", s) }
                } label: { Image(systemName: "ellipsis").frame(width: 24, height: 24) }
                    .menuStyle(.button).menuIndicator(.hidden).accessibilityLabel("예약 메뉴")
            }.buttonStyle(.plain).disabled(busy)
        }.padding(12).background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 9))
    }
    var body: some View {
        ScrollView {
            VStack(spacing: 8) { ForEach(items) { row($0) } }
        }
    }
}

/// Opened from the sidebar as a list, or from the composer with the current request.
struct ScheduleSheet: View {
    struct Request: Identifiable { let id = UUID(), rule: ScheduleRule? }
    @ObservedObject var model: Studio
    @ObservedObject var schedules = Schedules.shared
    @PanelState private var editing: ScheduleRule?
    @Environment(\.dismiss) private var dismiss
    private let direct: Bool

    init(model: Studio, start: ScheduleRule?) {
        self.model = model
        direct = start != nil
        _editing = PanelState(initialValue: start)
    }
    private var otherZone: Bool { schedules.offset != TimeZone.current.secondsFromGMT() }
    private func act(_ action: String, _ s: Schedule) {
        switch action {
        case "edit":
            schedules.error = ""
            editing = ScheduleRule(s)
        case "open":
            guard let run = s.last?.run else { return }
            dismiss()
            Task {
                await model.refresh()
                model.showReceipt(run)
            }
        default: Task { await schedules.call(action, s.id) }
        }
    }
    private var list: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("예약 작업").font(.headline)
                if schedules.busy { ProgressView().controlSize(.small) }
                Spacer()
                Button("새 예약") {
                    var rule = ScheduleRule()
                    rule.folder = model.folder
                    schedules.error = ""
                    editing = rule
                }.disabled(schedules.items == nil)
            }
            if !schedules.error.isEmpty { Text(verbatim: tr(schedules.error)).foregroundStyle(.orange).fixedSize(horizontal: false, vertical: true) }
            if let items = schedules.items {
                if items.isEmpty {
                    VStack(spacing: 6) {
                        Image(systemName: "clock").font(.system(size: 26)).foregroundStyle(.tertiary)
                        Text("예약한 작업이 없습니다.")
                        Text("정해진 시각에 요청을 자동으로 보냅니다.").font(.callout).foregroundStyle(.secondary)
                    }.frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    ScheduleList(items: items, offset: schedules.offset, busy: schedules.busy, folderName: { tr(model.folderName($0)) }, act: act)
                    if !schedules.background, items.contains(where: { $0.enabled == true }) {
                        Text("실행 Mac에 백그라운드 항목을 등록하지 못했습니다. 이 앱이 열려 있을 때만 예약을 실행합니다.")
                            .font(.caption).foregroundStyle(.orange)
                    }
                }
            } else { Spacer() }
            HStack {
                Text("실행 Mac이 켜져 있고 로그인되어 있어야 합니다. 여섯 시간 넘게 지난 예약은 건너뜁니다.").font(.caption).foregroundStyle(.secondary)
                Spacer()
                Button("닫기") { dismiss() }.keyboardShortcut(.cancelAction)
            }
        }
    }
    var body: some View {
        SwiftUI.Group {
            if let rule = editing {
                let current = model.current
                ScrollView {
                    ScheduleEditor(rule: rule, folders: model.folders, thread: current?.thread ?? "", threadTitle: current?.title ?? "",
                                   otherZone: otherZone, busy: schedules.busy, error: schedules.error,
                                   cancel: { if direct { dismiss() } else { editing = nil } },
                                   save: { rule in
                                       Task {
                                           guard let json = try? rule.json() else { return }
                                           if await schedules.call("scheduleSave", rule.id, rule: json) { editing = nil }
                                       }
                                   }).id(rule.id)
                }.scrollBounceBehavior(.basedOnSize)
            } else { list }
        }.padding(20).frame(width: 580, height: 520)
            .task { await schedules.call("schedules") }
    }
}
