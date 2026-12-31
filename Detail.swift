import SwiftUI

func readDetail(_ id:String) -> (RunDetail?,String?) {
    guard id.utf8.count==26, id.range(of:"^dev-[0-9]{8}-[0-9]{6}-[a-f0-9]{6}$",options:.regularExpression) != nil else {return(nil,"잘못된 작업 ID")}
    let (data,error)=fetch("detail "+id)
    guard let data=data,let value=try? JSONDecoder().decode(RunDetail.self,from:data),value.id==id else {return(nil,error ?? "작업 기록을 확인할 수 없습니다.")}
    return (value,nil)
}

struct DetailScreen:View {
    let job:Job
    let back:()->Void
    var changed:(String,String?)->Void={_,_ in}
    @PanelState private var sending=false
    @PanelState private var actionError:String?
    struct Reply:Decodable {let ok:Bool?, error:String?, child:String?}
    func submit(_ action:String,_ text:String){
        guard !sending,!busy,let d=detail,let version=d.version,
            d.finished==true || (["allow","deny"].contains(action) && d.approval?.nonce==text),
            let body=try? JSONSerialization.data(withJSONObject:["id":d.id,"version":version,"action":action,"text":text]) else{return}
        sending=true;actionError=nil
        DispatchQueue.global(qos:.userInitiated).async {
            let (data,problem)=fetch("action",body:body)
            let reply=data.flatMap{try? JSONDecoder().decode(Reply.self,from:$0)}
            DispatchQueue.main.async {
                sending=false
                if reply?.ok==true {changed(action,reply?.child)}
                else {actionError=reply?.error ?? problem ?? "처리 결과를 확인하려면 새로고침하세요."}
            }
        }
    }
    @PanelState var detail:RunDetail?
    @PanelState private var error:String?
    @PanelState private var busy=false
    @PanelState private var copied=false
    @PanelState private var time:Date?
    @Environment(\.controlActiveState) var active
    func reload(){
        guard !busy,!sending else {return}
        busy=true;actionError=nil
        let id=job.id
        DispatchQueue.global(qos:.userInitiated).async {
            let (result,problem)=readDetail(id)
            DispatchQueue.main.async {
                busy=false; error=problem
                if let value=result {detail=value;time=Date()}
            }
        }
    }
    var body:some View {
        VStack(alignment:.leading,spacing:11) {
            HStack {
                Button(action:back){Label("닫기",systemImage:"xmark").contentShape(Rectangle())}.disabled(sending).keyboardShortcut("[",modifiers:.command)
                Spacer()
                if busy || sending {ProgressView().controlSize(.small)}
                Button(action:reload){Image(systemName:"arrow.clockwise").frame(width:22,height:22)}.padding(.trailing,-4).disabled(busy || sending).keyboardShortcut("r").help("작업 다시 조회")
            }.overlay { Text(detail?.approval == nil ? "작업 상세" : "권한 요청").fontWeight(.semibold).allowsHitTesting(false) }
            .font(.system(size:13))
            Divider()
            if let error=error {
                Text(tr(error)+(detail == nil ? "" : tr(" · 마지막 조회 결과"))).font(.caption).foregroundStyle(.orange)
            }
            if let d=detail {
                ScrollView {
                    if let pending = d.approval {
                        VStack(alignment:.leading,spacing:16) {
                            if !d.reason.isEmpty { Text(trLines(d.reason)).lineSpacing(4).textSelection(.enabled).fixedSize(horizontal:false,vertical:true) }
                            PermissionCard(id:d.id,request:pending) { changed("permission",nil) }
                                .id(pending.nonce).disabled(busy || error != nil)
                            DisclosureGroup("작업 상세") { DetailBody(d:d).padding(.top,10) }
                        }.padding(.trailing,18).padding(.vertical,4)
                    } else {
                    DetailBody(d:d).textSelection(.enabled).frame(maxWidth:.infinity,alignment:.leading).padding(.trailing,18).padding(.vertical,3)
                    }
                }.padding(.trailing,-18).scrollBounceBehavior(.basedOnSize)
            } else {
                VStack(spacing:10) {
                    Text(job.name).font(.headline)
                    Text(tr(job.label)+" · "+tr(job.phase)).foregroundStyle(.secondary)
                    if !busy {Button("다시 시도",action:reload).buttonStyle(.bordered)}
                }.frame(maxWidth:.infinity,maxHeight:.infinity)
            }
            if let d=detail,d.finished==true {
                Divider()
                if let msg=actionError {Text(tr(msg)).font(.caption).foregroundStyle(.orange).fixedSize(horizontal:false,vertical:true)}
                ReviewActions(approved:d.approvedAt != nil,archived:d.archived==true,busy:busy || sending || error != nil,submit:submit)
            }
            Divider()
            HStack {
                Text(time.map{tr("조회 ")+stamp($0,"HH:mm:ss")} ?? tr(Endpoint.hostLabel)).foregroundStyle(.secondary)
                Spacer()
                Button {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(Endpoint.command + " status "+job.id,forType:.string)
                    copied=true
                    DispatchQueue.main.asyncAfter(deadline:.now()+1.5){copied=false}
                } label:{Label(copied ? "복사됨":"조회 명령 복사",systemImage:copied ? "checkmark":"doc.on.doc")}
            }.font(.caption)
        }.padding(.horizontal,18).padding(.vertical,14).buttonStyle(.plain)
        .onAppear {if detail==nil {reload()}}
        .onReceive(NotificationCenter.default.publisher(for: RelaySession.changed)) { _ in
            if active != .inactive && detail?.finished == false { reload() }
        }
        .task {
            while !Task.isCancelled {
                do {try await Task.sleep(nanoseconds:30_000_000_000)} catch {return}
                if active != .inactive && detail?.phase != "종료" {reload()}
            }
        }
    }
}
