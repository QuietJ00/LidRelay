import SwiftUI
import AppKit

enum Col {
    static let label: CGFloat = ["5시간", "주간"].reduce(CGFloat(34)) { width, key in
        let size = (tr(key) as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 12)])
        return max(width, ceil(size.width) + 1)
    }
    static let value:CGFloat=48, reset:CGFloat=100, mark:CGFloat=16, gap:CGFloat=7
    static let inset:CGFloat=18
}
enum ProviderMark {
    private static let names = ["GEMINI": "gemini", "CLAUDE": "claude", "CODEX": "chatgpt", "ANTIGRAVITY": "antigravity"]
    private static let symbols = ["GEMINI": "sparkle", "CLAUDE": "text.alignleft", "CODEX": "chevron.left.forwardslash.chevron.right", "ANTIGRAVITY": "sparkles"]
    private static let icons: [String: NSImage] = names.compactMapValues { name in
        let root = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/LidRelay/ProviderMarks")
        let url = root.appendingPathComponent(name + ".svg")
        guard let image = NSImage(contentsOf: url), image.size.width > 0, image.size.height > 0 else { return nil }
        image.isTemplate = true
        return image
    }
    static func image(_ key: String, installed: Bool) -> NSImage? {
        let provider = names.keys.first { key.uppercased().contains($0) } ?? key
        if installed, let icon = icons[provider] { return icon }
        return NSImage(systemSymbolName: symbols[provider] ?? "circle", accessibilityDescription: nil)
            ?? NSImage(systemSymbolName: "circle", accessibilityDescription: nil)
    }
}
func dayStamp(_ t:Double?)->String {
    guard let t=t else {return "—"}
    let d=Date(timeIntervalSince1970:t),c=Calendar.current
    if c.isDateInToday(d) {return tr("오늘 ")+stamp(d)}
    if c.isDateInTomorrow(d) {return tr("내일 ")+stamp(d)}
    if c.isDateInYesterday(d) {return tr("어제 ")+stamp(d)}
    return stamp(d,tr("M/d(E) HH:mm"))
}
func resetLabel(_ r:WindowRow)->String {
    if let t=r.reset {return dayStamp(t)}
    let x=(r.text ?? "").replacingOccurrences(of:" KST",with:"").trimmingCharacters(in:.whitespaces)
    return x.isEmpty ? "—" : x
}
private func untilLabel(_ t:Double?)->String? {
    guard let t=t else {return nil}
    let s=Int(t-Date().timeIntervalSince1970)
    guard s>0 else {return tr("초기화 시각 지남")}
    let h=s/3600,m=s%3600/60
    let body:String
    if h>=24 { body=String(format:tr("%d일 %d시간"),h/24,h%24) }
    else if h>0 { body=String(format:tr("%d시간 %d분"),h,m) }
    else { body=String(format:tr("%d분"),max(1,m)) }
    return body+tr(" 후 초기화")
}

struct BrandMark:View {
    @AppStorage("installedIcons") private var installedIcons = true
    let key:String
    var body:some View {
        if let i=ProviderMark.image(key, installed: installedIcons) {
            Image(nsImage:i).renderingMode(.template).resizable().interpolation(.high).aspectRatio(contentMode:.fit)
                .frame(width:14,height:14).frame(width:Col.mark,height:16).foregroundStyle(.primary).accessibilityHidden(true)
        } else {
            Image(systemName:"circle.dotted").frame(width:Col.mark,height:Col.mark).accessibilityHidden(true)
        }
    }
}

private struct UsageLine:View {
    let name:String, row:WindowRow
    let compact:Bool
    var body:some View {
        let p=min(100,max(0,row.remaining)), low=p<20
        let remaining=pct(p), reset=resetLabel(row)
        let detail=tr(name)+tr(" 잔여 ")+remaining+tr(" · 초기화 ")+(reset=="—" ? tr("시각 없음") : reset)
        HStack(spacing:Col.gap) {
            Text(tr(name)).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.9).frame(width:Col.label,alignment:.leading)
            GeometryReader { geo in
                ZStack(alignment:.leading) {
                    RoundedRectangle(cornerRadius:1.5).fill(Color.primary.opacity(0.1))
                    RoundedRectangle(cornerRadius:1.5).fill(low ? AnyShapeStyle(Color.red) : AnyShapeStyle(LinearGradient(colors: [Look.accent.opacity(0.75), Look.accent], startPoint: .leading, endPoint: .trailing)))
                        .frame(width:min(geo.size.width,max(p>0 ? 2:0,geo.size.width*CGFloat(p)/100)))
                }
            }.frame(height:compact ? 3 : 4)
            #if ENVIRONMENT_CONTRACT
            .measureControl("gauge-" + name)
            #endif
            Text(remaining).fontWeight(.medium).foregroundStyle(low ? Color.red : Color.primary).lineLimit(1)
                .frame(width:Col.value,alignment:.trailing)
                #if ENVIRONMENT_CONTRACT
                .measureControl("value-" + name)
                #endif
            Text(reset).foregroundStyle(.secondary).lineLimit(1).minimumScaleFactor(0.85).truncationMode(.tail)
                .frame(width:Col.reset,alignment:.trailing)
                #if ENVIRONMENT_CONTRACT
                .measureControl("time-" + name)
                #endif
        }
        .font(.system(size:compact ? 11.5 : 12)).monospacedDigit().frame(height:compact ? 15 : 16)
        .help(detail+(untilLabel(row.reset).map{" · "+$0} ?? ""))
        .accessibilityElement(children:.ignore)
        .accessibilityLabel(Text(detail))
    }
}

struct UsageBlock:View {
    let group:Group
    var compact = false
    var body:some View {
        let rows=group.ordered
        VStack(alignment:.leading,spacing:compact ? 2 : 4) {
            HStack(spacing:Col.gap) {
                BrandMark(key:group.key)
                Text(group.title).font(.system(size:12,weight:.semibold)).lineLimit(1).truncationMode(.tail)
                    .help(group.title).accessibilityAddTraits(.isHeader)
                Spacer(minLength:0)
                if group.stale==true && !rows.isEmpty {
                    Label("이전 값",systemImage:"exclamationmark.triangle").font(.system(size:11)).foregroundStyle(.orange).fixedSize()
                        .help("사용량을 조회하지 못해 이전 값을 표시합니다. CLI 로그인과 버전을 확인하세요.")
                }
            }
            VStack(alignment:.leading,spacing:compact ? 2 : 3) {
                if rows.isEmpty {
                    Text(group.stale==true ? "조회 실패 · CLI 로그인과 버전 확인" : "표시할 한도 없음").font(.system(size:11)).foregroundStyle(.secondary)
                } else {
                    ForEach(rows.indices,id:\.self) { i in UsageLine(name:rows[i].window,row:rows[i],compact:compact) }
                }
            }.padding(.leading,Col.mark+Col.gap)
        }
    }
}

extension Store {
    func visibleUsage(shared:Bool)->[Group] {
        groups.filter { enabled.contains($0.key) && (shared || $0.key != "ANTIGRAVITY" || $0.title != "Antigravity · Claude / GPT") }
    }
    func refreshUsageIfNeeded() {
        if !enabled.isEmpty && (errors["usage"] != nil || last["usage"].map{Date().timeIntervalSince($0)>=300} ?? true) {
            refresh("usage")
        }
    }
    func primaryUsage(_ key:String)->WindowRow? {
        let group=groups.first{$0.key==key && (key != "ANTIGRAVITY" || $0.title.contains("Gemini"))}
        return group?.row("5시간") ?? group?.row("주간")
    }
}
private func serviceName(_ key:String)->String {
    switch key {case "CLAUDE":return "Claude Code";case "CODEX":return "Codex";default:return "Antigravity · Gemini"}
}
struct UsageButton:View {
    @ObservedObject var store:Store
    let compact:Bool
    @PanelState private var presented=false
    @PanelState private var over=false
    private var keys:[String]{Store.providerKeys.filter{store.enabled.contains($0)}}
    private var stale:Bool {
        store.errors["usage"] != nil || (store.last["usage"].map{Date().timeIntervalSince($0)>360} ?? false)
    }
    private var figures:some View {
        HStack(spacing:4){
            ForEach(keys,id:\.self){ key in
                let row=store.primaryUsage(key)
                let value=row.map{pct($0.remaining)} ?? "—"
                let hint=serviceName(key)+" · "+(row.map{tr($0.window)+tr(" 잔여 ")+value+tr(" · 초기화 ")+resetLabel($0)} ?? tr("조회 정보 없음"))
                HStack(spacing:4) {
                    BrandMark(key:key)
                    Text(value).font(.system(size:11.5,weight:.medium)).monospacedDigit().lineLimit(1).minimumScaleFactor(0.82)
                        .foregroundStyle((row?.remaining ?? 100)<20 ? Color.red:Color.primary)
                }.help(hint).accessibilityElement(children:.ignore).accessibilityLabel(hint)
                if key != keys.last {Spacer(minLength:0)}
            }
            if keys.count<3 {Spacer(minLength:0)}
        }.opacity(stale ? 0.62:1)
    }
    var body:some View {
        Button{presented.toggle()}label:{
            if compact {
                Image(systemName:"gauge.with.dots.needle.50percent").frame(width:23,height:24).contentShape(Rectangle())
            } else {
                VStack(alignment:.leading,spacing:8){
                    HStack(spacing:6) {
                        Text("남은 사용량").font(.system(size:12,weight:.semibold))
                        if store.busy.contains("usage") {ProgressView().controlSize(.mini)}
                        Spacer()
                        if keys.isEmpty || stale {Text(tr(keys.isEmpty ? "표시 설정":"이전 기록")).font(.system(size:11))}
                        Image(systemName:"chevron.right").font(.system(size:9,weight:.semibold))
                    }.foregroundStyle(stale ? Color.orange:Color.secondary)
                    if !keys.isEmpty {figures}
                }.padding(.horizontal,9).padding(.vertical,8).frame(maxWidth:.infinity)
                    .background(Color.primary.opacity(over || presented ? 0.06:0),in:RoundedRectangle(cornerRadius:8)).contentShape(Rectangle())
            }
        }.buttonStyle(.plain).onHover{over=$0}
        .keyboardShortcut("u",modifiers:.command).help("사용량과 초기화 시각 보기 (⌘U)")
        .accessibilityLabel("사용량 상세 보기")
        .popover(isPresented:$presented,arrowEdge:compact ? .bottom:.trailing){
            UsageInspector(store:store).onAppear{store.refreshUsageIfNeeded()}
        }
    }
}
struct UsageInspector:View {
    @ObservedObject var store:Store
    @AppStorage("showSharedPool") private var shared=true
    private var groups:[Group] {store.visibleUsage(shared:shared)}
    var body:some View {
        VStack(alignment:.leading,spacing:9){
            HStack(spacing:7){
                Text("사용량").font(.system(size:13,weight:.semibold))
                if let date=store.last["usage"],!store.enabled.isEmpty {
                    Text(String(format:tr("%@ 기준"), Calendar.current.isDateInToday(date) ? stamp(date):stamp(date,"M/d HH:mm"))).font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Button{store.refresh("usage")}label:{
                    ZStack{
                        if store.busy.contains("usage"){ProgressView().controlSize(.small)}
                        else{Image(systemName:"arrow.clockwise")}
                    }.frame(width:22,height:22)
                }.disabled(store.busy.contains("usage") || store.enabled.isEmpty).help("사용량 새로고침").accessibilityLabel("사용량 새로고침")
                Menu{
                    ForEach(Store.providerKeys,id:\.self){key in
                        Toggle(serviceName(key),isOn:Binding(get:{store.enabled.contains(key)},set:{store.setEnabled(key,$0)}))
                    }
                    if store.enabled.contains("ANTIGRAVITY"){
                        Divider()
                        Toggle("Antigravity · Claude / GPT 추가 표시",isOn:$shared)
                    }
                }label:{Image(systemName:"slider.horizontal.3").frame(width:22,height:22)}.menuStyle(.button).menuIndicator(.hidden).fixedSize().help("위젯과 함께 표시할 서비스").accessibilityLabel("표시할 서비스 선택")
            }.buttonStyle(.plain)
            Divider()
            if let issue=store.errors["usage"],!store.enabled.isEmpty {
                Label(tr(issue)+(groups.isEmpty ? "":tr(" · 이전 조회 기록")),systemImage:"exclamationmark.triangle").foregroundStyle(.orange).font(.caption).fixedSize(horizontal:false,vertical:true)
            }
            if groups.isEmpty {
                Text(store.enabled.isEmpty ? tr("오른쪽 위에서 표시할 서비스를 선택하세요.") : store.busy.contains("usage") ? String(format:tr("%@에서 사용량을 확인하고 있습니다."),tr(Endpoint.hostLabel)) : tr("조회 가능한 사용량이 없습니다.")).font(.callout).foregroundStyle(.secondary).padding(.vertical,8)
            } else {
                HStack(spacing:Col.gap) {
                    Text("서비스").frame(maxWidth:.infinity,alignment:.leading)
                    Text("남음").fixedSize()
                    Text("초기화").frame(width:Col.reset,alignment:.trailing)
                }.font(.system(size:11,weight:.medium)).foregroundStyle(.secondary)
                ForEach(groups.indices,id:\.self){i in UsageBlock(group:groups[i],compact:true)}
            }
        }.padding(.horizontal,14).padding(.vertical,12).frame(width:328).fixedSize(horizontal:false,vertical:true)
    }
}
