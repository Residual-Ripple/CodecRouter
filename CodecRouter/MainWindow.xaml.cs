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

        // HEVC 且未配置播放器时提示
        if (rule.Target == PlayerTarget.Custom && string.IsNullOrWhiteSpace(rule.ExePath))
        {
            StatusText.Text = "该编码需要自定义播放器，尚未设置";
            var r = MessageBox.Show(this,
                $"检测到 {probe.CodecDisplay}，按规则应使用自定义播放器，但还没有设置播放器路径。\n\n现在去设置吗？",
                "需要设置播放器", MessageBoxButton.YesNo, MessageBoxImage.Warning);
            if (r == MessageBoxResult.Yes) OpenSettings();
            return;
        }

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
            // 短暂停留让用户看到结果，然后关闭主页面
            await Task.Delay(1200);
            Close();
        }
        else
        {
            StatusText.Text = "打开失败：" + outcome.Message;
        }
    }

    private void ShowResult(string path, ProbeResult probe, CodecRule rule)
    {
        EmptyState.Visibility = Visibility.Collapsed;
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