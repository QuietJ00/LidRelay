using Relay;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
public static class Program
{
    [STAThread]
    public static void Main()
    {
        var folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "LidRelay", "Chats");
        if (Environment.GetEnvironmentVariable("GITHUB_ACTIONS") != "true" || Directory.Exists(folder)) throw new Exception("Requires clean CI environment");
        var app = new Desktop.App(); app.InitializeComponent();
        var c = new Chat { Title = "분기별 매출 검토", Project = "Reports", Turns = [new("가장 많이 성장한 지역은 어디인가요?", "서울이 전년 대비 12% 성장했습니다.", "GPT"), new("다음으로 확인할 항목은?", "신규 고객과 재구매 고객을 나눠서 비교하세요.", "Claude · 검토 GPT")] };
        c.Save(folder);
        var window = new Desktop.Main(); window.Show();
        SynchronizationContext.SetSynchronizationContext(new DispatcherSynchronizationContext(window.Dispatcher));
        T Get<T>(string id) where T : FrameworkElement => (T)window.FindName(id) ?? throw new Exception(id);
        void Click(string id) => Get<Button>(id).RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        void Capture(string name, Window dialog = null)
        {
            window.Dispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
            window.UpdateLayout();
            var ids = new List<string> { "History", "Search", "Prefs", "Refresh", "NewChat" };
            if (Get<StackPanel>("SetupRows").IsVisible) ids.AddRange(["Welcome", "SetupRows"]);
            else ids.AddRange(["Send", "Input", "Attach", "Actions", "Delete"]);
            if (name == "team")
            {
                ids.AddRange(["Mode", "Author", "Editor", "Arrow"]);
                var toolbar = new[] { "Attach", "Mode", "Author", "Arrow", "Editor", "Send" }.Select(id => Get<FrameworkElement>(id)).ToArray();
                for (int i = 1; i < toolbar.Length; i++)
                {
                    var previous = toolbar[i-1];
                    var left = previous.TranslatePoint(new Point(previous.ActualWidth, previous.ActualHeight/2),window);
                    var right = toolbar[i].TranslatePoint(new Point(0, toolbar[i].ActualHeight/2),window);
                    if (left.X > right.X+1 || Math.Abs(left.Y-right.Y)>3) throw new Exception("Composer alignment");
                }
            }
            foreach (var id in ids)
            {
                var item = Get<FrameworkElement>(id);
                var pt = item.TranslatePoint(new Point(), window);
                if (!item.IsVisible || item.ActualHeight < 15 || pt.X < 0 || pt.Y < 0 || pt.X + item.ActualWidth > window.ActualWidth + 1 || pt.Y + item.ActualHeight > window.ActualHeight + 1) throw new Exception("Clipping: " + id);
            }
            var target = dialog ?? window;
            var image = new RenderTargetBitmap((int)target.ActualWidth, (int)target.ActualHeight, 96, 96, PixelFormats.Pbgra32);
            var baseLayer = new DrawingVisual();
            // RenderTargetBitmap omits the native DWM backdrop. Composite the requested theme first.
#pragma warning disable WPF0001
            bool dark = app.ThemeMode == ThemeMode.Dark;
#pragma warning restore WPF0001
            var backdrop = dark ? new SolidColorBrush(Color.FromRgb(32,32,32)) : SystemColors.WindowBrush;
            using (var ctx = baseLayer.RenderOpen()) ctx.DrawRectangle(backdrop, null, new Rect(0, 0, target.ActualWidth, target.ActualHeight));
            image.Render(baseLayer);
            image.Render(target);
            if (dark)
            {
                byte[] pixels = new byte[image.PixelWidth * image.PixelHeight * 4];
                image.CopyPixels(pixels, image.PixelWidth * 4, 0);
                int bright = 0;
                for (int i=1; i<pixels.Length; i+=4) if (pixels[i] > 170) bright++;
                if (bright < 150 || bright > image.PixelWidth * image.PixelHeight / 2)
                    throw new Exception("Missing dark surface or foreground in " + name);
            }
            var encoder = new PngBitmapEncoder(); encoder.Frames.Add(BitmapFrame.Create(image));
            using var stream = File.Create(name + ".png"); encoder.Save(stream);
        }
        Capture("start");
        foreach (var row in Get<StackPanel>("SetupRows").Children.Cast<Border>())
        {
            if (((DockPanel)row.Child).Children[0] is not Button install ||
                install.Content.ToString() != "설치" || !install.IsVisible || install.ActualWidth < 60)
                throw new Exception("Missing direct install control");
        }
        if (Get<StackPanel>("SetupRows").Children.Count != 3 || Get<TextBox>("Input").IsVisible || Get<Button>("Delete").IsVisible)
            throw new Exception("Disconnected controls");
        window.Width = 948; window.Height = 580; Click("Refresh"); Capture("compact");
        if (Get<TextBlock>("ScanStatus").Text.Length == 0) throw new Exception("No scan status");
        window.Dispatcher.BeginInvoke(DispatcherPriority.ApplicationIdle, new Action(() => {
            var settings = window.OwnedWindows.Cast<Window>().Single();
            Capture("settings",settings);
            settings.Close();
        }));
        Click("Prefs");
#pragma warning disable WPF0001
        app.ThemeMode = ThemeMode.Dark;
#pragma warning restore WPF0001
        Capture("dark");
        var history = Get<ListBox>("History"); if (history.Items.Count != 1) throw new Exception("Initial list " + history.Items.Count);
        history.SelectedIndex = 0;
        if (!Get<Button>("Delete").IsEnabled) throw new Exception("Conversation not selected");
        var input = Get<TextBox>("Input"); input.Text = "unfinished";
        Click("NewChat");
        if (history.SelectedIndex != -1 || input.Text.Length > 0) throw new Exception("Selection was not reset");
        history.SelectedIndex = 0;
        if (input.Text != "unfinished") throw new Exception("Lost draft");
        var search = Get<TextBox>("Search"); search.Text = "no match";
        if (history.Items.Count != 0) throw new Exception("Search");
        search.Text = "12%"; if (history.Items.Count != 1) throw new Exception("Full text");
        search.Clear(); window.Width = 948; window.Height = 580;
        Capture("conversation");
        input.Clear(); Click("Delete"); Get<ComboBox>("Folder").SelectedIndex = 2;
        if (history.Items.Count != 1) throw new Exception("Trash");
        var mock=Path.GetFullPath("Tests/bin/Release/net10.0");
        File.Copy(Path.Combine(mock,"Tests.exe"),Path.Combine(mock,"codex.exe"),true);
        Environment.SetEnvironmentVariable("PATH",mock+Path.PathSeparator+Environment.GetEnvironmentVariable("PATH"));
        Click("Refresh");Click("NewChat");
        if (Get<StackPanel>("SetupRows").Children.Count != 0) throw new Exception("Stale onboarding");
        input.Text="한글";Click("Send");
        var until=DateTime.UtcNow.AddSeconds(25);
        while(!input.IsEnabled && DateTime.UtcNow<until){
            window.Dispatcher.Invoke(()=>{},DispatcherPriority.ApplicationIdle);
            Thread.Sleep(20);
        }
        if(input.Text!="" || !Directory.GetFiles(folder,"*.json").Any(f=>System.Text.Json.JsonSerializer.Deserialize<Chat>(File.ReadAllText(f))?.Turns.Last().Answer=="초안"))
            throw new Exception("UI to CLI round-trip failed");
        Capture("sent");
        File.Copy(Path.Combine(mock,"Tests.exe"), Path.Combine(mock,"claude.exe"),true);
        Click("Refresh");
        Get<ComboBox>("Mode").SelectedIndex = 1;
        Click("Refresh");
        if(Get<ComboBox>("Mode").SelectedIndex != 1 || Get<ComboBox>("Author").SelectedIndex == Get<ComboBox>("Editor").SelectedIndex)
            throw new Exception("Provider refresh reset collaboration");
        Capture("team");
        Get<ComboBox>("Author").SelectedIndex=1;
        if(Get<ComboBox>("Editor").SelectedIndex==1) throw new Exception("Duplicate reviewer");
        Get<ComboBox>("Author").SelectedIndex=0;
        input.Text="한글"; Click("Send");
        until=DateTime.UtcNow.AddSeconds(25);
        while(!input.IsEnabled && DateTime.UtcNow<until){
            window.Dispatcher.Invoke(()=>{},DispatcherPriority.ApplicationIdle);
            Thread.Sleep(20);
        }
        if(!input.IsEnabled || !Directory.GetFiles(folder,"*.json").Any(f=>System.Text.Json.JsonSerializer.Deserialize<Chat>(File.ReadAllText(f))?.Turns.Last().Answer=="검토됨"))
            throw new Exception("Collaboration round-trip failed");
        var large = new Chat { Title = "long-thread", Turns = Enumerable.Range(1,500).Select(i=>new Turn($"Q{i}","text","GPT")).ToList() };
        large.Save(folder);
        var timer = System.Diagnostics.Stopwatch.StartNew();
        var reopened = new Desktop.Main(); reopened.Show();
        var list=(ListBox)reopened.FindName("History");
        list.SelectedItem=list.Items.Cast<Chat>().Single(chat=>chat.Id==large.Id);
        reopened.UpdateLayout();
        var stack=(StackPanel)reopened.FindName("Messages");
        Console.WriteLine($"BENCH WPF reopen500 ms={timer.ElapsedMilliseconds} children={stack.Children.Count}");
        if(stack.Children.Count > 120 || stack.Children[0] is not Button earlier) throw new Exception("Unbounded conversation startup");
        int initial=stack.Children.Count;
        earlier.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
        if(stack.Children.Count<=initial) throw new Exception("Previous turns hidden");
        reopened.Close();
        window.Close(); app.Shutdown(); Console.WriteLine("PASS Windows WPF interactions");
    }
}
