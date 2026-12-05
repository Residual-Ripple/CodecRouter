using System.IO;
using System.Windows;
using System.Windows.Input;
using Microsoft.Win32;

namespace CodecRouter;

public partial class MainWindow : Window
{
    private static readonly HashSet<string> VideoExts = new(StringComparer.OrdinalIgnoreCase)
    {
        ".mp4", ".m4v", ".mov", ".mkv", ".webm", ".avi", ".divx", ".3gp", ".3g2", ".f4v",
        ".ts", ".m2ts", ".mts", ".m2t", ".wmv", ".asf", ".flv",
        ".mpg", ".mpeg", ".vob", ".m1v", ".m2v", ".mpv", ".rm", ".rmvb", ".ogv", ".ogg"
    };

    private readonly AppSettings _settings = AppSettings.Load();
    private string? _currentFile;
    private ProbeResult? _currentProbe;

    public MainWindow()
    {
        InitializeComponent();
        RefreshRecent();
        // 支持命令行 / “打开方式”传入文件
        var args = Environment.GetCommandLineArgs();
        if (args.Length > 1 && File.Exists(args[1]))
            Loaded += (_, _) => OpenAndRoute(args[1]);
    }

    // ---- 无边框窗口标题栏 ----
    private void TitleBar_MouseDown(object sender, MouseButtonEventArgs e)
    {
        if (e.ClickCount == 2) { ToggleMax(); return; }
        if (e.ButtonState == MouseButtonState.Pressed) DragMove();
    }

    private void Min_Click(object sender, RoutedEventArgs e) => WindowState = WindowState.Minimized;
    private void Max_Click(object sender, RoutedEventArgs e) => ToggleMax();
    private void Close_Click(object sender, RoutedEventArgs e) => Close();

    private void ToggleMax() =>
        WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;

    private void Window_StateChanged(object? sender, EventArgs e)
    {
        // 无边框最大化时限制在工作区，避免遮任务栏
        if (WindowState == WindowState.Maximized)
        {
            MaxHeight = SystemParameters.WorkArea.Height;
            MaxWidth = SystemParameters.WorkArea.Width;
        }
        else
        {
            MaxHeight = double.PositiveInfinity;
            MaxWidth = double.PositiveInfinity;
        }
    }

    private void Open_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog
        {
            Title = "选择视频文件",
            Filter = "视频文件|*.mp4;*.m4v;*.mov;*.mkv;*.webm;*.avi;*.divx;*.3gp;*.3g2;*.f4v;*.ts;*.m2ts;*.mts;*.m2t;*.wmv;*.asf;*.flv;*.mpg;*.mpeg;*.vob;*.m1v;*.m2v;*.mpv;*.rm;*.rmvb;*.ogv;*.ogg|所有文件|*.*"
        };
        if (dlg.ShowDialog(this) == true)
            OpenAndRoute(dlg.FileName);
    }

    private void Window_DragOver(object sender, DragEventArgs e)
    {
        e.Effects = e.Data.GetDataPresent(DataFormats.FileDrop)
            ? DragDropEffects.Copy : DragDropEffects.None;
        e.Handled = true;
    }

    private void Window_Drop(object sender, DragEventArgs e)
    {
        if (e.Data.GetData(DataFormats.FileDrop) is string[] files && files.Length > 0)
            OpenAndRoute(files[0]);
    }

    private async void OpenAndRoute(string path)
    {
        if (!File.Exists(path)) { StatusText.Text = "文件不存在"; return; }
        if (!VideoExts.Contains(Path.GetExtension(path)))
        {
            var r = MessageBox.Show(this,
                "该扩展名不在视频列表中，仍要尝试识别并播放吗？",
                "编码路由播放器", MessageBoxButton.YesNo, MessageBoxImage.Question);
            if (r != MessageBoxResult.Yes) return;
        }

        StatusText.Text = "正在识别编码…";
        var probe = CodecProbe.Probe(path);
        var rule = _settings.RuleFor(probe.Codec);

        _currentFile = path;
        _currentProbe = probe;
        ShowResult(path, probe, rule);

        // 未配置（或自定义路径为空）→ 主页面列出播放器让用户选择
        if (rule.Target == PlayerTarget.Unconfigured ||
            (rule.Target == PlayerTarget.Custom && string.IsNullOrWhiteSpace(rule.ExePath)))
        {
            ShowPicker(probe);
            return;
        }

        await LaunchAndClose(path, probe, rule);
    }

    private async Task LaunchAndClose(string path, ProbeResult probe, CodecRule rule)
    {
        string targetName = rule.Target switch
        {
            PlayerTarget.MoviesAndTv => "电影和电视",
            PlayerTarget.Custom => Path.GetFileNameWithoutExtension(rule.ExePath),
            _ => "系统默认播放器"
        };
        StatusText.Text = $"识别编码完成（{probe.CodecDisplay}），正在打开 {targetName}…";

        var outcome = PlayerLauncher.Launch(path, rule, _settings);
        if (outcome.Success)
        {
            AddRecent(path);
            StatusText.Text = $"已打开 {targetName}，本窗口即将关闭";
            await Task.Delay(1200);
            Close();
        }
        else
        {
            StatusText.Text = "打开失败：" + outcome.Message;
        }
    }

    // ---- 未配置编码：主页面播放器选择 ----
    private void ShowPicker(ProbeResult probe)
    {
        ResultState.Visibility = Visibility.Collapsed;
        PickerState.Visibility = Visibility.Visible;
        PickerTitle.Text = $"{probe.CodecDisplay} 尚未配置播放器";
        PickerHint.Text = "「电影和电视」无法播放该编码。请选择一个播放器打开本次文件：";

        var players = PlayerScanner.ScanCached(_settings);
        foreach (var c in _settings.CustomPlayers)
            if (File.Exists(c.ExePath) &&
                !players.Any(p => string.Equals(p.ExePath, c.ExePath, StringComparison.OrdinalIgnoreCase)))
                players.Add(new InstalledPlayer(c.Name, c.ExePath, IsCustom: true));
        // 用户配置过的播放器排前面
        var used = _settings.Rules.Values
            .Where(r => r.Target == PlayerTarget.Custom && r.ExePath.Length > 0)
            .Select(r => r.ExePath).ToHashSet(StringComparer.OrdinalIgnoreCase);
        players = players.OrderByDescending(p => used.Contains(p.ExePath))
                         .ThenBy(p => p.Name, StringComparer.OrdinalIgnoreCase).ToList();

        PickerList.ItemsSource = players;
        PickerList.SelectedIndex = players.Count > 0 ? 0 : -1;
        PickerPlayBtn.IsEnabled = players.Count > 0;
        StatusText.Text = players.Count > 0
            ? "请选择播放器（双击列表项直接打开）"
            : "未扫描到播放器，请点「浏览其他播放器…」手动指定";
    }

    private async void PickerPlay_Click(object sender, RoutedEventArgs e)
    {
        if (PickerList.SelectedItem is not InstalledPlayer p || _currentFile == null || _currentProbe == null) return;
        await PlayWithChosen(p);
    }

    private async void Picker_DoubleClick(object sender, MouseButtonEventArgs e)
    {
        if (PickerList.SelectedItem is not InstalledPlayer p || _currentFile == null || _currentProbe == null) return;
        await PlayWithChosen(p);
    }

    private async Task PlayWithChosen(InstalledPlayer p)
    {
        var rule = new CodecRule { Target = PlayerTarget.Custom, ExePath = p.ExePath };
        if (PickerRemember.IsChecked == true && _currentProbe != null)
        {
            _settings.Rules[_currentProbe.Codec] = rule;
            _settings.Save();
        }
        PickerState.Visibility = Visibility.Collapsed;
        ResultState.Visibility = Visibility.Visible;
        if (_currentFile != null && _currentProbe != null)
            ShowResult(_currentFile, _currentProbe, rule);
        await LaunchAndClose(_currentFile!, _currentProbe!, rule);
    }

    private async void PickerBrowse_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog
        {
            Title = "选择播放器程序",
            Filter = "程序 (*.exe)|*.exe|所有文件|*.*"
        };
        if (dlg.ShowDialog(this) != true || _currentFile == null || _currentProbe == null) return;
        var name = Path.GetFileNameWithoutExtension(dlg.FileName);
        await PlayWithChosen(new InstalledPlayer(name, dlg.FileName));
    }

    private void ShowResult(string path, ProbeResult probe, CodecRule rule)
    {
        EmptyState.Visibility = Visibility.Collapsed;
        PickerState.Visibility = Visibility.Collapsed;
        ResultState.Visibility = Visibility.Visible;
        FileNameText.Text = Path.GetFileName(path);
        FilePathText.Text = path;
        ContainerText.Text = probe.Container;
        CodecText.Text = probe.CodecDisplay;
        TargetText.Text = rule.Target switch
        {
            PlayerTarget.MoviesAndTv => "电影和电视",
            PlayerTarget.Custom => string.IsNullOrWhiteSpace(rule.ExePath)
                ? "自定义（未设置）"
                : Path.GetFileNameWithoutExtension(rule.ExePath),
            PlayerTarget.Unconfigured => "未配置",
            _ => "系统默认"
        };
        DetailText.Text = probe.Detail;
    }

    private void Replay_Click(object sender, RoutedEventArgs e)
    {
        if (_currentFile != null) OpenAndRoute(_currentFile);
    }

    private void Detail_Click(object sender, RoutedEventArgs e)
    {
        if (_currentProbe == null || _currentFile == null) return;
        var rule = _settings.RuleFor(_currentProbe.Codec);
        MessageBox.Show(this,
            $"文件：{_currentFile}\n容器：{_currentProbe.Container}\n编码：{_currentProbe.CodecDisplay}\n识别依据：{_currentProbe.Detail}\n\n路由规则：{rule.Target switch { PlayerTarget.MoviesAndTv => "Win10 电影和电视", PlayerTarget.Custom => "自定义播放器 → " + rule.ExePath, _ => "系统默认关联" }}",
            "识别详情", MessageBoxButton.OK, MessageBoxImage.Information);
    }

    private void Settings_Click(object sender, RoutedEventArgs e) => OpenSettings();

    private void OpenSettings()
    {
        var win = new SettingsWindow(_settings) { Owner = this };
        win.ShowDialog();
        _settings.Save();
        if (_currentFile != null && _currentProbe != null)
            ShowResult(_currentFile, _currentProbe, _settings.RuleFor(_currentProbe.Codec));
    }

    private void AddRecent(string path)
    {
        _settings.RecentFiles.Remove(path);
        _settings.RecentFiles.Insert(0, path);
        if (_settings.RecentFiles.Count > 8)
            _settings.RecentFiles.RemoveRange(8, _settings.RecentFiles.Count - 8);
        _settings.Save();
        RefreshRecent();
    }

    private void RefreshRecent()
    {
        RecentList.Items.Clear();
        foreach (var f in _settings.RecentFiles)
            RecentList.Items.Add(new RecentItem(Path.GetFileName(f), f));
        RecentCountText.Text = _settings.RecentFiles.Count > 0 ? $"{_settings.RecentFiles.Count} 项" : "";
    }

    private record RecentItem(string Name, string Path);

    private void Recent_DoubleClick(object sender, MouseButtonEventArgs e)
    {
        if (RecentList.SelectedItem is RecentItem item)
            OpenAndRoute(item.Path);
    }
}