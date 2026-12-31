using DocumentFormat.OpenXml;
using DocumentFormat.OpenXml.Packaging;
using DocumentFormat.OpenXml.Validation;
using W = DocumentFormat.OpenXml.Wordprocessing;
using X = DocumentFormat.OpenXml.Spreadsheet;
using P = DocumentFormat.OpenXml.Presentation;
using A = DocumentFormat.OpenXml.Drawing;
namespace Relay;

public static class Export
{
    public static void Write(string path, string text)
    {
        string ext = Path.GetExtension(path).ToLowerInvariant();
        string tmp = path + "." + Guid.NewGuid() + ".tmp";
        try
        {
            using (var stream = new FileStream(tmp, FileMode.CreateNew, FileAccess.ReadWrite))
            {
                var lines = text.Replace("\r", "").Split('\n');
                switch (ext)
                {
                    case ".docx": Word(stream, lines); break;
                    case ".xlsx": Sheet(stream, lines); break;
                    case ".pptx": Slides(stream, lines); break;
                    case ".md":
                    case ".txt":
                        using (var writer = new StreamWriter(stream)) writer.Write(text);
                        break;
                    default: throw new IOException("지원하지 않는 확장자입니다.");
                }
            }
            if (ext is ".docx" or ".xlsx" or ".pptx")
            {
                using OpenXmlPackage check = ext switch
                {
                    ".docx" => WordprocessingDocument.Open(tmp, false),
                    ".xlsx" => SpreadsheetDocument.Open(tmp, false),
                    _ => PresentationDocument.Open(tmp, false)
                };
                var error = new OpenXmlValidator().Validate(check).FirstOrDefault();
                if (error != null) throw new IOException(error.Description);
            }
            File.Move(tmp, path, true);
        }
        finally { File.Delete(tmp); }
    }
    static void Word(Stream s, string[] lines)
    {
        using var doc = WordprocessingDocument.Create(s, WordprocessingDocumentType.Document);
        var body = new W.Body();
        foreach (var line in lines)
        {
            bool heading = line.StartsWith('#');
            var props = new W.RunProperties(new W.Bold { Val = heading }, new W.FontSize { Val = heading ? "32" : "22" });
            body.Append(new W.Paragraph(new W.Run(props, new W.Text(heading ? line.TrimStart('#', ' ') : line) { Space = SpaceProcessingModeValues.Preserve })));
        }
        doc.AddMainDocumentPart().Document = new W.Document(body);
    }
    static void Sheet(Stream s, string[] lines)
    {
        using var doc = SpreadsheetDocument.Create(s, SpreadsheetDocumentType.Workbook);
        var book = doc.AddWorkbookPart(); var sheet = book.AddNewPart<WorksheetPart>();
        var data = new X.SheetData();
        foreach (var line in lines)
        {
            var row = new X.Row();
            var table = line.TrimStart().StartsWith('|');
            var content = line.Trim();
            if (table) content = content.Length > 1 && content.EndsWith('|') ? content[1..^1] : content[1..];
            var fields = table ? content.Split('|') : line.Split('\t');
            if (table && fields.All(f => System.Text.RegularExpressions.Regex.IsMatch(f.Trim(), @"^:?-{3,}:?$"))) continue;
            if (fields.Length > 16384) throw new IOException("열 개수 초과");
            foreach (var field in fields)
            {
                if (field.Length > 32767) throw new IOException("셀 길이 초과");
                row.Append(new X.Cell(new X.InlineString(new X.Text(field))) { DataType = X.CellValues.InlineString });
            }
            data.Append(row);
        }
        sheet.Worksheet = new X.Worksheet(data);
        book.Workbook = new X.Workbook(new X.Sheets(new X.Sheet { Id = book.GetIdOfPart(sheet), SheetId = 1U, Name = "LidRelay" }));
    }
    static P.ShapeTree Tree() => new(new P.NonVisualGroupShapeProperties(new P.NonVisualDrawingProperties { Id = 1U, Name = "Group" }, new P.NonVisualGroupShapeDrawingProperties(), new P.ApplicationNonVisualDrawingProperties()), new P.GroupShapeProperties());
    static P.Shape Box(uint id, string text, long y, int size)
    {
        var xfrm = new A.Transform2D(new A.Offset { X = 700000L, Y = y }, new A.Extents { Cx = 10700000L, Cy = id == 2 ? 970000L : 4500000L });
        var body = new P.TextBody(new A.BodyProperties(new A.NormalAutoFit()) { Wrap = A.TextWrappingValues.Square }, new A.ListStyle());
        foreach (var line in text.Split('\n'))
        {
            var props = new A.RunProperties(new A.SolidFill(new A.RgbColorModelHex { Val = id == 2 ? "142339" : "29394B" })) { FontSize = size, Bold = id == 2 };
            body.Append(new A.Paragraph(new A.Run(props, new A.Text(line))));
        }
        return new P.Shape(new P.NonVisualShapeProperties(new P.NonVisualDrawingProperties { Id = id, Name = "Text " + id }, new P.NonVisualShapeDrawingProperties { TextBox = true }, new P.ApplicationNonVisualDrawingProperties()), new P.ShapeProperties(xfrm, new A.PresetGeometry(new A.AdjustValueList()) { Preset = A.ShapeTypeValues.Rectangle }), body);
    }
    static void Slides(Stream s, string[] lines)
    {
        using var doc = PresentationDocument.Create(s, PresentationDocumentType.Presentation);
        var p = doc.AddPresentationPart(); var ids = new P.SlideIdList();
        var master = p.AddNewPart<SlideMasterPart>(); var layout = master.AddNewPart<SlideLayoutPart>(); layout.AddPart(master);
        var theme = master.AddNewPart<ThemePart>();
        theme.Theme = new A.Theme("""
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="LidRelay">
<a:themeElements><a:clrScheme name="Relay"><a:dk1><a:srgbClr val="142339"/></a:dk1><a:lt1><a:srgbClr val="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="29394B"/></a:dk2><a:lt2><a:srgbClr val="F3F4F6"/></a:lt2><a:accent1><a:srgbClr val="4361AD"/></a:accent1><a:accent2><a:srgbClr val="538982"/></a:accent2><a:accent3><a:srgbClr val="99554B"/></a:accent3><a:accent4><a:srgbClr val="CB975C"/></a:accent4><a:accent5><a:srgbClr val="9D78AC"/></a:accent5><a:accent6><a:srgbClr val="397288"/></a:accent6><a:hlink><a:srgbClr val="254ACB"/></a:hlink><a:folHlink><a:srgbClr val="76369B"/></a:folHlink></a:clrScheme>
<a:fontScheme name="Relay"><a:majorFont><a:latin typeface="Segoe UI"/><a:ea typeface="Malgun Gothic"/><a:cs typeface="Arial"/></a:majorFont><a:minorFont><a:latin typeface="Segoe UI"/><a:ea typeface="Malgun Gothic"/><a:cs typeface="Arial"/></a:minorFont></a:fontScheme>
<a:fmtScheme name="Relay"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/></a:ln><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/></a:ln></a:lnStyleLst>
<a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme>
</a:themeElements></a:theme>
""");
        p.AddPart(theme);
        layout.SlideLayout = new P.SlideLayout(new P.CommonSlideData(Tree()), new P.ColorMapOverride(new A.MasterColorMapping())) { Type = P.SlideLayoutValues.Blank };
        master.SlideMaster = new P.SlideMaster(new P.CommonSlideData(Tree()), new P.ColorMap { Background1 = A.ColorSchemeIndexValues.Light1, Text1 = A.ColorSchemeIndexValues.Dark1, Background2 = A.ColorSchemeIndexValues.Light2, Text2 = A.ColorSchemeIndexValues.Dark2, Accent1 = A.ColorSchemeIndexValues.Accent1, Accent2 = A.ColorSchemeIndexValues.Accent2, Accent3 = A.ColorSchemeIndexValues.Accent3, Accent4 = A.ColorSchemeIndexValues.Accent4, Accent5 = A.ColorSchemeIndexValues.Accent5, Accent6 = A.ColorSchemeIndexValues.Accent6, Hyperlink = A.ColorSchemeIndexValues.Hyperlink, FollowedHyperlink = A.ColorSchemeIndexValues.FollowedHyperlink }, new P.SlideLayoutIdList(new P.SlideLayoutId { Id = 2147483649U, RelationshipId = master.GetIdOfPart(layout) }));
        uint n = 256; string title = "LidRelay"; var body = new List<string>();
        void Page()
        {
            var slide = p.AddNewPart<SlidePart>(); slide.AddPart(layout);
            var tree = Tree(); tree.Append(Box(2, title, 440000, 3000)); tree.Append(Box(3, string.Join("\n", body), 1680000, 1850));
            slide.Slide = new P.Slide(new P.CommonSlideData(tree), new P.ColorMapOverride(new A.MasterColorMapping()));
            ids.Append(new P.SlideId { Id = n++, RelationshipId = p.GetIdOfPart(slide) }); body.Clear();
        }
        foreach (var line in lines.Where(l => !string.IsNullOrWhiteSpace(l)))
        {
            if (line.StartsWith('#')) { if (body.Count > 0 || title != "LidRelay") Page(); title = line.TrimStart('#', ' '); continue; }
            foreach(var chunk in line.EnumerateRunes().Chunk(220)){
                var part=string.Concat(chunk);
                if(body.Count>=6 || body.Sum(t=>t.Length)+part.Length>260 && body.Count>0)Page();
                body.Add(part);
            }
        }
        Page();
        p.Presentation = new P.Presentation(new P.SlideMasterIdList(new P.SlideMasterId { Id = 2147483648U, RelationshipId = p.GetIdOfPart(master) }), ids, new P.SlideSize { Cx = 12192000, Cy = 6858000 }, new P.NotesSize { Cx = 6858000L, Cy = 9144000L });
    }
}
