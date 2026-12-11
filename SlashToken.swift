import Foundation

struct SlashToken: Equatable {
    let range: NSRange, query: String
    static func at(_ text:String, _ caret:NSRange) -> Self? {
        let s=text as NSString
        guard caret.length==0, caret.location>0, caret.location<=s.length else {return nil}
        func word(_ u:unichar)->Bool {(65...90).contains(u) || (97...122).contains(u) || (48...57).contains(u) || [45,46,58,64,95].contains(u)}
        func space(_ u:unichar)->Bool {UnicodeScalar(u).map(CharacterSet.whitespacesAndNewlines.contains) == true}
        var start=caret.location-1
        while start>0 && word(s.character(at:start)) {start-=1}
        guard s.character(at:start)==47, start==0 || space(s.character(at:start-1)) else {return nil}
        var end=caret.location
        while end<s.length && word(s.character(at:end)) {end+=1}
        guard end==s.length || space(s.character(at:end)) else {return nil}
        return Self(range:NSRange(location:start,length:end-start),query:s.substring(with:NSRange(location:start+1,length:caret.location-start-1)).lowercased())
    }
    func insertion(_ name:String, in text:String) -> (String,Int) {
        let addSpace=NSMaxRange(range)==text.utf16.count
        let skip=addSpace || (text as NSString).character(at:NSMaxRange(range))==32 ? 1 : 0
        return ("/"+name+(addSpace ? " " : ""),range.location+1+name.utf16.count+skip)
    }
}
