using System.Diagnostics;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Automation;
using System.Windows.Media;
using Relay;

namespace Desktop;

public sealed class Contrast : System.Windows.Data.IValueConverter
{
    public object Convert(object value, Type target, object parameter, System.Globalization.CultureInfo culture)
        => value is SolidColorBrush b && b.Color.R * 299 + b.Color.G * 587 + b.Color.B * 114 > 150000 ? Brushes.Black : Brushes.White;
    public object ConvertBack(object value, Type target, object parameter, System.Globalization.CultureInfo culture)
        => throw new NotSupportedException();
}

public partial class Main
{
    static readonly (string Name, string Tool, string Guide)[] Catalog = [
        ("GPT", "Codex CLI", "https://developers.openai.com/codex/cli/"),
        ("Claude", "Claude Code", "https://code.claude.com/docs/en/setup"),
        ("Gemini", "Antigravity CLI", "https://antigravity.google/docs/getting-started/?app=antigravity&tab=cli")
    ];

    Button GuideButton(string name, string url)
    {
        var button = new Button { Content = "설치 안내 ↗", ToolTip = url, VerticalAlignment = VerticalAlignment.Center };
        AutomationProperties.SetName(button, name + " 공식 설치 안내 열기");
        button.Click += (_, _) => {
            try { Process.Start(new ProcessStartInfo(url) { UseShellExecute = true }); }
            catch (Exception ex) { Warn(ex.Message); }
        };
        return button;
    }

    void Scan(object sender, RoutedEventArgs e)
    {
        if (running != null) return;
        var found = Provider.Find();
        var available = found.Where(p => prefs.Get(p.Name).Enabled).Select(prefs.Configure).ToList();
        var author = (Author.SelectedItem as Provider)?.Name;
        var editor = (Editor.SelectedItem as Provider)?.Name;
        var mode = Mode.SelectedIndex;
        Author.ItemsSource = available;
        Editor.ItemsSource = available.ToList();
        Author.SelectedItem = available.Find(p => p.Name == author) ?? available.FirstOrDefault();
        Editor.SelectedItem = available.Find(p => p.Name == editor && p != (Author.SelectedItem as Provider))
            ?? available.Find(p => p != (Author.SelectedItem as Provider));
        Mode.IsEnabled = available.Count > 1;
        Mode.SelectedIndex = available.Count > 1 ? mode : 0;
        bool ready = available.Count > 0;
        Author.Visibility = Mode.Visibility = ready ? Visibility.Visible : Visibility.Collapsed;
        NoProvider.Visibility = ready ? Visibility.Collapsed : Visibility.Visible;
        NoProvider.Text = found.Count == 0 ? "AI 연결" : "사용할 AI 선택";
        ModeChanged(this, null!);
        if (!ready) Info.Text = "";
        SetupRows.Children.Clear();
        WelcomeTitle.Text = ready ? "무엇을 도와드릴까요?" :
            found.Count == 0 ? "AI 도구를 연결하세요" : "사용할 AI를 켜세요";
        WelcomeDetail.Text = ready ? "" : found.Count == 0 ?
            "하나를 설치하고 로그인한 후 ‘다시 찾기’를 누르세요." : "설정에서 사용할 AI를 선택하고 저장하세요.";
        if (!ready)
        {
            foreach (var item in Catalog)
            {
                var provider = found.Find(p => p.Name == item.Name);
                var line = new DockPanel();
                var action = provider == null ? GuideButton(item.Name, item.Guide) : new Button { Content = "설정 열기" };
                if (provider != null) action.Click += Settings;
                DockPanel.SetDock(action, Dock.Right);
                line.Children.Add(action);
                var text = new StackPanel { VerticalAlignment = VerticalAlignment.Center };
                text.Children.Add(new TextBlock { Text = item.Name, FontWeight = FontWeights.SemiBold, FontSize = 16 });
                text.Children.Add(new TextBlock { Text = item.Tool + (provider == null ? "  ·  찾지 못함" : "  ·  꺼짐"), Opacity = .7, Margin = new(0,2,0,0) });
                line.Children.Add(text);
                SetupRows.Children.Add(new Border { CornerRadius = new(10), Background = new SolidColorBrush(Color.FromArgb(20,128,128,128)), Padding = new(18,10,14,10), Margin = new(0,3,0,3), Child = line });
            }
        }
        ScanStatus.Text = !ready && sender == Refresh ? (found.Count == 0 ? $"찾은 도구 없음  ·  {DateTime.Now:HH:mm:ss}" : $"도구 {found.Count}개 발견") : "";
        Send.IsEnabled = !current.Trashed && ready;
        UpdateSurface();
    }

    void UpdateSurface()
    {
        bool empty = current.Turns.Count == 0;
        bool setup = empty && Author.SelectedItem == null && Input.Text.Length == 0 && files.Count == 0;
        Manage.Visibility = empty ? Visibility.Collapsed : Visibility.Visible;
        Welcome.Visibility = empty && (setup || Author.SelectedItem != null) && running == null ? Visibility.Visible : Visibility.Collapsed;
        Scroll.Visibility = empty ? Visibility.Collapsed : Visibility.Visible;
        Composer.Visibility = setup || current.Trashed ? Visibility.Collapsed : Visibility.Visible;
        if (Author.SelectedItem == null) Info.Text = empty ? "" : "새 대화에서 AI를 연결하세요.";
    }
}
