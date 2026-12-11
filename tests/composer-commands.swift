func exercise(_ input:String,_ prefix:String, _ command:String,_ expected:String) {
    let cursor=NSRange(location:prefix.utf16.count,length:0)
    let t=SlashToken.at(input,cursor)!
    let (word,pos)=t.insertion(command,in:input)
    let result=(input as NSString).replacingCharacters(in:t.range,with:word)
    precondition(result==expected && pos<=result.utf16.count)
}
exercise("/","/","team","/team ")
exercise("⚽️ 분석 /te","⚽️ 분석 /te","team","⚽️ 분석 /team ")
exercise("앞 /te 뒤","앞 /te","team","앞 /team 뒤")
exercise("앞 /teeeee 뒤","앞 /te","team","앞 /team 뒤")
exercise("줄\n/a","줄\n/a","astro","줄\n/astro ")
exercise("검토 /codex:re", "검토 /codex:re", "codex:review", "검토 /codex:review ")
exercise("/claude:review@abc", "/claude:review@abc", "claude:review@123456789abc", "/claude:review@123456789abc ")
for s in ["https://","/tmp/a","path/hi","이미 /team ","일/이"] {
    precondition(SlashToken.at(s,NSRange(location:s.utf16.count,length:0))==nil)
}
precondition(SlashToken.at("/team",NSRange(location:1,length:2))==nil)
print("PASS slash insertion, suffix, Unicode, URL/path and selection")

let beforeBreak=SlashToken.at("/t\n다음",NSRange(location:2,length:0))!
precondition(beforeBreak.insertion("team",in:"/t\n다음").1==5)
