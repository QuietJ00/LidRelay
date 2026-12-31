using System.Windows;
using System.Windows.Controls;
using System.Windows.Automation;
using System.Text.Json;
using System.IO;
using Relay;
namespace Desktop;

public partial class Main
{
    Options prefs = new();
    string PrefFile => Path.Combine(Path.GetDirectoryName(root)!, "preferences.json");
    void LoadOptions()
    {
        try
        {
            if (File.Exists(PrefFile)) prefs = Options.Parse(File.ReadAllText(PrefFile));
        }
        catch (Exception) { prefs=Options.Disabled(); Warn("설정을 읽을 수 없습니다. 설정에서 사용할 AI를 다시 선택하세요."); }
        SetTheme();
    }
    void SetTheme()
    {
#pragma warning disable WPF0001 // ThemeMode is opt-in for WPF on .NET 10.
        Application.Current.ThemeMode = prefs.Theme switch { 1 => System.Windows.ThemeMode.Light, 2 => System.Windows.ThemeMode.Dark, _ => System.Windows.ThemeMode.System };
#pragma warning restore WPF0001
    }
    void Settings(object sender, RoutedEventArgs e)
    {
        var window = new Window { Title = "설정", Owner = this, Width = 588, SizeToContent = SizeToContent.Height, WindowStartupLocation = WindowStartupLocation.CenterOwner, ResizeMode = ResizeMode.NoResize };
        var panel = new StackPanel { Margin = new(24) };
        window.Content = panel;
        ComboBox Field(string title, string[] values, int index, double width)
        {
            var c = new ComboBox { Width = width, ItemsSource = values, SelectedIndex = Math.Max(0, index), Margin = new(4, 0, 0, 0) };
            AutomationProperties.SetName(c, title); return c;
        }
        var theme = new ListBox { Background = new System.Windows.Media.SolidColorBrush(System.Windows.Media.Color.FromArgb(26,128,128,128)), Padding = new(3), BorderThickness = new(0), Width = 292, Height = 40 };
        AutomationProperties.SetName(theme, "화면 모드");
        ScrollViewer.SetHorizontalScrollBarVisibility(theme,ScrollBarVisibility.Disabled);
        ScrollViewer.SetVerticalScrollBarVisibility(theme,ScrollBarVisibility.Disabled);
        var cells = new FrameworkElementFactory(typeof(System.Windows.Controls.Primitives.UniformGrid));
        cells.SetValue(System.Windows.Controls.Primitives.UniformGrid.RowsProperty, 1);
        theme.ItemsPanel = new ItemsPanelTemplate(cells);
        foreach (var title in new[] { "라이트 모드", "다크 모드", "자동" })
            theme.Items.Add(new ListBoxItem { Content = title, Style = (Style)FindResource("Segment") });
        theme.SelectedIndex = (prefs.Theme + 2) % 3;
        var row = new DockPanel(); row.Children.Add(theme); DockPanel.SetDock(theme, Dock.Right);
        row.Children.Add(new TextBlock { Text = "화면 모드", VerticalAlignment = VerticalAlignment.Center }); panel.Children.Add(row);
        var list = Provider.Find();
        var actions = new List<Action<Options>>();
        panel.Children.Add(new TextBlock { Text = "AI 도구", FontSize = 18, FontWeight = FontWeights.SemiBold, Margin = new(0,22,0,6) });
        if (list.Count > 0)
        {
            var header = new StackPanel { Orientation = Orientation.Horizontal, Margin = new(0, 6, 0, 0) };
            foreach (var (label, width) in new[] { ("사용할 AI", 115), ("모델", 242), ("추론 강도", 130) })
                header.Children.Add(new TextBlock { Width = width, Text = label, Opacity = .75 });
            panel.Children.Add(header);
        }
        foreach (var provider in list)
        {
            var name = provider.Name;
            var current = prefs.Get(name);
            var r = new StackPanel { Orientation = Orientation.Horizontal, Margin = new(0, 10, 0, 0) };
            var use = new CheckBox { Content = name, Width = 110, IsChecked = current.Enabled, VerticalAlignment = VerticalAlignment.Center };
            string[] models = Options.Models(name); string[] efforts = ["", "low", "medium", "high"];
            var model = Field(name + " 모델", models.Select(x => x == "" ? "CLI 기본값" : x).ToArray(), Array.IndexOf(models, current.Model), 238);
            var effort = Field(name + " 추론 강도", ["CLI 기본값", "낮음", "중간", "높음"], Array.IndexOf(efforts, current.Effort), 130);
            model.IsEnabled = models.Length > 1; effort.IsEnabled = name != "Gemini";
            r.Children.Add(use); r.Children.Add(model); r.Children.Add(effort); panel.Children.Add(r);
            actions.Add(p => p.Choices[name] = new(use.IsChecked == true, models[model.SelectedIndex], efforts[effort.SelectedIndex]));
        }
        foreach (var item in Catalog.Where(x => !list.Any(p => p.Name == x.Name)))
        {
            var line = new DockPanel { Margin = new(0,10,0,0) };
            var state = new TextBlock { Text = item.Tool + "  ·  찾지 못함", VerticalAlignment = VerticalAlignment.Center, Opacity = .7 };
            var guide = InstallButton(item, window, state);
            DockPanel.SetDock(guide, Dock.Right); line.Children.Add(guide);
            line.Children.Add(new TextBlock { Text = item.Name, Width = 115, VerticalAlignment = VerticalAlignment.Center });
            line.Children.Add(state);
            panel.Children.Add(line);
        }
        var save = new Button { Content = "저장", MinWidth = 88, IsDefault = true, Margin = new(0, 24, 0, 0), HorizontalAlignment = HorizontalAlignment.Right };
        save.Click += (_, _) =>
        {
            var settings = prefs.WithTheme((theme.SelectedIndex + 1) % 3);
            foreach (var set in actions) set(settings);
            if (list.Count > 0 && list.All(c=>!settings.Get(c.Name).Enabled)) { MessageBox.Show(window, "사용할 AI를 하나 이상 선택하세요."); return; }
            try
            {
                File.WriteAllText(PrefFile + ".tmp", JsonSerializer.Serialize(settings)); File.Move(PrefFile + ".tmp", PrefFile, true);
                prefs = settings; window.DialogResult = true;
            }
            catch (Exception ex) { MessageBox.Show(window, ex.Message); }
        };
        panel.Children.Add(save);
        if (window.ShowDialog() == true) { SetTheme(); Scan(this, new()); }
    }
}
