using Relay;
using System.Windows;
using System.Windows.Controls;
using Microsoft.Win32;
namespace Desktop;

public partial class Main
{
    void Compare(string answer)
    {
        var dialog = new OpenFileDialog { Title = "변경할 원본 선택", Filter = "코드 및 텍스트|*.txt;*.md;*.py;*.java;*.kt;*.cpp;*.cs;*.js;*.ts;*.rs;*.go;*.swift;*.css;*.html;*.json" };
        if (dialog.ShowDialog(this) != true) return;
        try
        {
            var change = new Change(dialog.FileName, answer);
            var w = new Window { Title = "코드 변경 검토", Owner = this, Width = 940, Height = 640, MinWidth = 640, MinHeight = 360, WindowStartupLocation = WindowStartupLocation.CenterOwner };
            var panel = new DockPanel { Margin = new(18) };
            w.Content = panel;
            var title = new TextBlock { Text = change.PathName, TextWrapping = TextWrapping.Wrap, Margin = new(0, 0, 0, 12) };
            DockPanel.SetDock(title, Dock.Top); panel.Children.Add(title);
            var apply = new Button { Content = "원본 백업 후 전체 교체", HorizontalAlignment = HorizontalAlignment.Right, Padding = new(12, 6, 12, 6), Margin = new(0, 12, 0, 0) };
            apply.Click += (_, _) => w.DialogResult = true;
            DockPanel.SetDock(apply, Dock.Bottom); panel.Children.Add(apply);
            var grid = new Grid(); panel.Children.Add(grid);
            foreach (var (label, code) in new[] { ("현재 파일", change.Before), ("제안된 파일", change.After) })
            {
                grid.ColumnDefinitions.Add(new());
                var box = new TextBox { FontFamily = new("Consolas"), IsReadOnly = true, Text = code, HorizontalScrollBarVisibility = ScrollBarVisibility.Auto, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
                var group = new GroupBox { Header = label, Content = box, Margin = new(4) };
                Grid.SetColumn(group, grid.ColumnDefinitions.Count - 1); grid.Children.Add(group);
            }
            if (w.ShowDialog() == true) Warn("저장했습니다. 원본 백업\n" + change.Apply());
        }
        catch (Exception ex) { Warn(ex.Message); }
    }
}
