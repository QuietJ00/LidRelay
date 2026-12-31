using System.IO.Compression;
using System.Text;
using System.Xml;
using System.Xml.Linq;
using System.Text.RegularExpressions;

namespace Relay;

internal static class Deck
{
    // Follow package relationships only. Slide filenames can be out of order and
    // the numeric suffix of a notes part need not match the owning slide.
    internal static string Read(ZipArchive package)
    {
        var seen = new HashSet<string>(StringComparer.Ordinal);
        long remaining = 32 * 1024 * 1024;
        XElement Part(string path)
        {
            if (!seen.Add(path)) throw new IOException("중복된 슬라이드 또는 메모입니다.");
            var entry = package.GetEntry(path) ?? throw new IOException("누락된 발표 자료 구성 요소 · " + path);
            if ((remaining -= entry.Length) < 0) throw new IOException("압축 해제 한도 초과");
            using var stream = entry.Open();
            using var reader = XmlReader.Create(stream,new() { DtdProcessing = DtdProcessing.Prohibit,
                XmlResolver = null, MaxCharactersInDocument = 8000000 });
            return XElement.Load(reader);
        }
        var links = Part("ppt/_rels/presentation.xml.rels").Elements()
            .Where(x => ((string?)x.Attribute("Type"))?.EndsWith("/slide",StringComparison.Ordinal)==true &&
                        (string?)x.Attribute("TargetMode") != "External")
            .ToDictionary(x => (string?)x.Attribute("Id") ?? "", x => (string?)x.Attribute("Target") ?? "");
        var order = Part("ppt/presentation.xml").Elements().SingleOrDefault(x=>x.Name.LocalName=="sldIdLst")
            ?? throw new IOException("슬라이드 순서를 읽을 수 없습니다.");
        var output = new StringBuilder();
        int number=0;
        bool hasText=false;
        void Append(string path, bool notes)
        {
            output.AppendLine($"[{number}] {path}");
            foreach(var p in Part(path).Descendants().Where(x=>x.Name.LocalName=="p"))
            {
                if (notes && p.Ancestors().FirstOrDefault(x=>x.Name.LocalName=="sp") is XElement shape &&
                    shape.Descendants().Any(x=>x.Name.LocalName=="ph" && (string?)x.Attribute("type") is "sldNum" or "dt" or "hdr" or "ftr" or "sldImg")) continue;
                var text=string.Concat(p.Descendants().Where(x=>x.Name.LocalName=="t").Select(x=>x.Value));
                hasText |= !string.IsNullOrWhiteSpace(text);
                output.AppendLine(text);
                if(output.Length>Inputs.Max) throw new IOException("첨부 본문이 너무 큽니다.");
            }
        }
        foreach(var slide in order.Elements().Where(x=>x.Name.LocalName=="sldId"))
        {
            number++;
            var id=slide.Attributes().SingleOrDefault(a=>a.Name.LocalName=="id" && a.Name.NamespaceName.Length>0)?.Value;
            if(id==null || !links.TryGetValue(id,out var target) ||
                !Regex.IsMatch(target,@"\A(?:/ppt/)?slides/slide[0-9]+\.xml\z")) throw new IOException($"{number}쪽 연결을 확인하세요.");
            var name=Path.GetFileName(target);
            Append("ppt/slides/"+name,false);
            var rel="ppt/slides/_rels/"+name+".rels";
            if(package.GetEntry(rel)==null) continue;
            foreach(var link in Part(rel).Elements().Where(x=>((string?)x.Attribute("Type"))?.EndsWith("/notesSlide",StringComparison.Ordinal)==true))
            {
                var path=(string?)link.Attribute("Target") ?? "";
                if((string?)link.Attribute("TargetMode")=="External" ||
                   !Regex.IsMatch(path,@"\A(?:\.\./|/ppt/)notesSlides/notesSlide[0-9]+\.xml\z"))
                    throw new IOException($"{number}쪽 발표자 메모 연결을 확인하세요.");
                Append("ppt/notesSlides/"+Path.GetFileName(path),true);
            }
        }
        if(!hasText || output.Length>Inputs.Max) throw new IOException("발표 자료에서 읽을 수 있는 본문이 없거나 한도를 넘었습니다.");
        return output.ToString();
    }
}
