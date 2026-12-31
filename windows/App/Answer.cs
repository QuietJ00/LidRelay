using System.Windows.Input;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Documents;
using System.Windows.Media;
using System.Text.RegularExpressions;

namespace Desktop;

public partial class Main
{
    static FrameworkElement Answer(string text)
    {
        // Plain runs only. Never interpret returned markup as executable XAML, remote images or links.
        if (text.Length > 100000 || text.Count(c => c == '\n') > 900)
            return new TextBox { Text = text, IsReadOnly = true, TextWrapping = TextWrapping.Wrap, BorderThickness = new(0), Background = Brushes.Transparent };
        var doc = new FlowDocument { PagePadding = new(4), FontFamily = new("Segoe UI"), FontSize = 15 };
        var lines = text.Replace("\r", "").Split('\n');
        bool code = false;
        for (int i = 0; i < lines.Length; i++)
        {
            string line = lines[i];
            if (line.StartsWith("```"))
            {
                code = !code;
                continue;
            }
            if (!code && line.Trim().StartsWith('|') && i + 1 < lines.Length && Regex.IsMatch(lines[i + 1], @"^\s*\|[\s:|-]+\|\s*$"))
            {
                var table = new Table { CellSpacing = 0, Margin = new(0, 8, 0, 12) };
                var rows = new TableRowGroup(); table.RowGroups.Add(rows);
                int start = i;
                while (i < lines.Length && lines[i].TrimStart().StartsWith('|'))
                {
                    if (i != start + 1)
                    {
                        var row = new TableRow();
                        foreach (var field in lines[i].Trim().Trim('|').Split('|'))
                        {
                            var content = new Paragraph(new Run(field.Trim())) { Margin = new(0) };
                            row.Cells.Add(new TableCell(content) { Padding = new(6), BorderBrush = Brushes.Gray, BorderThickness = new(0, 0, 0, 0.5), FontWeight = i == start ? FontWeights.Bold : FontWeights.Normal });
                        }
                        rows.Rows.Add(row);
                    }
                    i++;
                }
                i--; doc.Blocks.Add(table); continue;
            }
            var para = new Paragraph { Margin = new(0, 0, 0, code ? 0 : 6) };
            if (code) { para.FontFamily = new("Consolas"); para.Inlines.Add(new Run(line)); }
            else
            {
                if (line.StartsWith("#") && line.TrimStart('#').StartsWith(' '))
                {
                    para.FontSize = line.StartsWith("##") ? 17 : 20; para.FontWeight = FontWeights.SemiBold;
                    line = line.TrimStart('#', ' ');
                }
                if (line.StartsWith("- ")) line = "•  " + line[2..];
                int part = 0;
                foreach (var segment in line.Split("**"))
                    para.Inlines.Add(new Run(segment) { FontWeight = part++ % 2 == 1 ? FontWeights.Bold : para.FontWeight });
            }
            doc.Blocks.Add(para);
        }
        var box = new RichTextBox(doc) { IsReadOnly = true, BorderThickness = new(0), Background = Brushes.Transparent, Padding = new(0), VerticalScrollBarVisibility = ScrollBarVisibility.Disabled };
        box.PreviewMouseWheel+=(_,e)=>{
            if(Keyboard.Modifiers!=ModifierKeys.None)return;
            e.Handled=true;
            if(box.Parent is UIElement parent)parent.RaiseEvent(new MouseWheelEventArgs(e.MouseDevice,e.Timestamp,e.Delta){RoutedEvent=UIElement.MouseWheelEvent});
        };
        return box;
    }
}
