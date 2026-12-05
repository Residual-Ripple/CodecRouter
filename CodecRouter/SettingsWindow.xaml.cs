using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using Microsoft.Win32;

namespace CodecRouter;

public partial class SettingsWindow : Window
{
    private readonly AppSettings _settings;
    private readonly Dictionary<string, Row> _rows = new();
    private List<InstalledPlayer> _players = new();

    private record Row(ComboBox Target, ComboBox Installed, TextBox Exe, TextBox Args);

    public SettingsWindow(AppSettings settings)
    {
        InitializeComponent();
        _settings = settings;
        RefreshPlayerList();
        BuildRows();
        RefreshIntegrationStatus();
    }

    private void RefreshPlayerList(bool forceScan = false)
    {
        _players = PlayerScanner.ScanCached(_settings, forceScan);
        // 合并手动添加的播放器（去重：同路径以手动条目优先，便于移除）
        foreach (var c in _settings.CustomPlayers)
        {
            if (!File.Exists(c.ExePath)) continue;
            var full = Path.GetFullPath(c.ExePath);
            _players.RemoveAll(p => string.Equals(p.ExePath, full, StringComparison.OrdinalIgnoreCase));
            _players.Add(new InstalledPlayer(c.Name, full, IsCustom: true));
        }
        _players = _players.OrderBy(p => p.Name, StringComparer.OrdinalIgnoreCase).ToList();
        PlayersList.ItemsSource = _players;
        int custom = _players.Count(p => p.IsCustom);
        ScanStatusText.Text = $"发现 {_players.Count} 个播放器" + (custom > 0 ? $"（含 {custom} 个手动添加）" : "");
    }

    private void AddPlayer_Click(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog
        {
            Title = "选择播放器主程序（绿色版请直接定位到解压目录）",
            Filter = "程序 (*.exe)|*.exe|所有文件|*.*"
        };
        if (dlg.ShowDialog(this) != true) return;

        string defaultName = Path.GetFileNameWithoutExtension(dlg.FileName);
        string? name = PromptName(defaultName);
        if (name == null) return; // 取消

        var full = Path.GetFullPath(dlg.FileName);
        _settings.CustomPlayers.RemoveAll(c =>
            string.Equals(c.ExePath, full, StringComparison.OrdinalIgnoreCase));
        _settings.CustomPlayers.Add(new CustomPlayer { Name = name, ExePath = full });
        _settings.Save();
        RefreshPlayerList();
        RebuildRowsPreservingEdits();
    }

    private void RemovePlayer_Click(object sender, RoutedEventArgs e)
    {
        if ((sender as Button)?.Tag is not InstalledPlayer p || !p.IsCustom) return;
        _settings.CustomPlayers.RemoveAll(c =>
            string.Equals(c.ExePath, p.ExePath, StringComparison.OrdinalIgnoreCase));
        _settings.Save();
        RefreshPlayerList();
        RebuildRowsPreservingEdits();
    }

    /// <summary>简易名称输入对话框（与主界面同风格）。</summary>
    private string? PromptName(string defaultName)
    {
        var win = new Window
        {
            Title = "添加播放器",
            Width = 420,
            SizeToContent = SizeToContent.Height,
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
            Owner = this,
            ResizeMode = ResizeMode.NoResize,
            Background = (Brush)FindResource("Bg1Brush"),
            FontFamily = (FontFamily)FindResource("UiFont")
        };
        var root = new StackPanel { Margin = new Thickness(20) };
        root.Children.Add(new TextBlock
        {
            Text = "播放器名称",
            Foreground = (Brush)FindResource("FgBrush"),
            FontSize = 13,
            Margin = new Thickness(0, 0, 0, 8)
        });
        var box = new TextBox
        {
            Text = defaultName,
            Style = (Style)FindResource("DarkTextBox")
        };
        box.SelectAll();
        root.Children.Add(box);
        var btns = new StackPanel
        {
            Orientation = Orientation.Horizontal,
            HorizontalAlignment = HorizontalAlignment.Right,
            Margin = new Thickness(0, 18, 0, 0)
        };
        var ok = new Button { Content = "确定", Style = (Style)FindResource("AccentButton"), MinWidth = 80 };
        var cancel = new Button { Content = "取消", Style = (Style)FindResource("FlatButton"), MinWidth = 80, Margin = new Thickness(10, 0, 0, 0) };
        ok.Click += (_, _) => { win.DialogResult = true; };
        cancel.Click += (_, _) => { win.DialogResult = false; };
        btns.Children.Add(ok);
        btns.Children.Add(cancel);
        root.Children.Add(btns);
        win.Content = root;
        win.Loaded += (_, _) => box.Focus();
        if (win.ShowDialog() != true) return null;
        var name = box.Text.Trim();
        return name.Length > 0 ? name : defaultName;
    }

    private void RebuildRowsPreservingEdits()
    {
        var snapshot = _rows.ToDictionary(kv => kv.Key, kv => new CodecRule
        {
            Target = (PlayerTarget)kv.Value.Target.SelectedIndex,
            ExePath = kv.Value.Exe.Text,
            Arguments = kv.Value.Args.Text
        });
        foreach (var (c, r) in snapshot) _settings.Rules[c] = r;
        BuildRows();
    }

    // ---- 无边框窗口 ----
    private void TitleBar_MouseDown(object sender, System.Windows.Input.MouseButtonEventArgs e)
    {
        if (e.ButtonState == System.Windows.Input.MouseButtonState.Pressed) DragMove();
    }

    private void Close_Click(object sender, RoutedEventArgs e) => Close();

    private void Window_StateChanged(object? sender, EventArgs e)
    {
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

    private void Nav_Changed(object sender, SelectionChangedEventArgs e)
    {
        if (RulesPage == null) return; // 初始化期间
        int i = NavList.SelectedIndex;
        RulesPage.Visibility = i == 0 ? Visibility.Visible : Visibility.Collapsed;
        PlayersPage.Visibility = i == 1 ? Visibility.Visible : Visibility.Collapsed;
        IntegrationPage.Visibility = i == 2 ? Visibility.Visible : Visibility.Collapsed;
    }

    // ---------- 路由规则 ----------

    private void BuildRows()
    {
        RulesPanel.Children.Clear();
        _rows.Clear();
        foreach (var codec in AppSettings.KnownCodecs)
        {
            var rule = _settings.RuleFor(codec);

            // 第一行：编码名 | 播放方式 | 已装播放器下拉 | 浏览
            var grid = new Grid { Margin = new Thickness(0, 6, 0, 2) };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(128) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(160) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var label = new TextBlock
            {
                Text = AppSettings.CodecNames[codec],
                Foreground = (Brush)FindResource("TextBrush"),
                FontSize = 13,
                VerticalAlignment = VerticalAlignment.Center,
                TextTrimming = TextTrimming.CharacterEllipsis
            };
            Grid.SetColumn(label, 0);
            grid.Children.Add(label);

            var combo = new ComboBox
            {
                ItemsSource = new[] { "电影和电视", "自定义播放器", "系统默认", "未配置" },
                SelectedIndex = (int)rule.Target,
                VerticalAlignment = VerticalAlignment.Center,
                Margin = new Thickness(8, 0, 8, 0)
            };
            Grid.SetColumn(combo, 1);
            grid.Children.Add(combo);

            var installed = new ComboBox
            {
                VerticalAlignment = VerticalAlignment.Center,
                FontSize = 11,
                ToolTip = "选择扫描到或手动添加的播放器"
            };
            installed.Items.Add("选择播放器…");
            foreach (var p in _players) installed.Items.Add(p.Name);
            // 按已保存路径反查列表，回显用户上次的选择
            int match = 0;
            if (!string.IsNullOrWhiteSpace(rule.ExePath))
            {
                string saved;
                try { saved = Path.GetFullPath(rule.ExePath); }
                catch { saved = rule.ExePath; }
                for (int i = 0; i < _players.Count; i++)
                    if (string.Equals(_players[i].ExePath, saved, StringComparison.OrdinalIgnoreCase))
                    { match = i + 1; break; }
            }
            installed.SelectedIndex = match;
            Grid.SetColumn(installed, 2);
            grid.Children.Add(installed);

            var browse = new Button
            {
                Content = "浏览…",
                Style = (Style)FindResource("FlatButton"),
                Height = 28,
                MinWidth = 64,
                Padding = new Thickness(10, 0, 10, 0),
                Margin = new Thickness(8, 0, 0, 0),
                FontSize = 12,
                VerticalAlignment = VerticalAlignment.Center
            };
            Grid.SetColumn(browse, 3);
            grid.Children.Add(browse);

            // 第二行：路径框独占整行（完整可见，不再被挤压）
            var exe = new TextBox
            {
                Text = rule.ExePath,
                Style = (Style)FindResource("DarkTextBox"),
                Margin = new Thickness(0, 4, 0, 0),
                ToolTip = "自定义播放器 exe 完整路径"
            };

            // 第三行：启动参数
            var args = new TextBox
            {
                Text = rule.Arguments,
                Style = (Style)FindResource("DarkTextBox"),
                Foreground = (Brush)FindResource("DimBrush"),
                FontSize = 11,
                Margin = new Thickness(0, 4, 0, 4),
                ToolTip = "启动参数，{file} 代表视频路径"
            };

            installed.SelectionChanged += (_, _) =>
            {
                int i = installed.SelectedIndex;
                if (i > 0)
                {
                    exe.Text = _players[i - 1].ExePath;
                    combo.SelectedIndex = (int)PlayerTarget.Custom;
                }
            };
            browse.Click += (_, _) =>
            {
                var dlg = new OpenFileDialog
                {
                    Title = "选择播放器程序",
                    Filter = "程序 (*.exe)|*.exe|所有文件|*.*"
                };
                if (dlg.ShowDialog(this) == true)
                {
                    exe.Text = dlg.FileName;
                    combo.SelectedIndex = (int)PlayerTarget.Custom;
                }
            };

            void UpdateVisibility()
            {
                bool custom = combo.SelectedIndex == (int)PlayerTarget.Custom;
                installed.Visibility = custom ? Visibility.Visible : Visibility.Collapsed;
                browse.Visibility = custom ? Visibility.Visible : Visibility.Collapsed;
                exe.Visibility = custom ? Visibility.Visible : Visibility.Collapsed;
                args.Visibility = custom ? Visibility.Visible : Visibility.Collapsed;
            }
            combo.SelectionChanged += (_, _) => UpdateVisibility();
            UpdateVisibility();

            var stack = new StackPanel();
            stack.Children.Add(grid);
            stack.Children.Add(exe);
            stack.Children.Add(args);
            stack.Children.Add(new Separator
            {
                Background = (Brush)FindResource("LineBrush"),
                Margin = new Thickness(0, 4, 0, 4)
            });
            RulesPanel.Children.Add(stack);
            _rows[codec] = new Row(combo, installed, exe, args);
        }
    }

    private void Rescan_Click(object sender, RoutedEventArgs e)
    {
        RefreshPlayerList(forceScan: true);
        RebuildRowsPreservingEdits();
    }

    private void Save_Click(object sender, RoutedEventArgs e)
    {
        foreach (var (codec, row) in _rows)
        {
            var target = (PlayerTarget)row.Target.SelectedIndex;
            var exePath = row.Exe.Text.Trim();
            if (target == PlayerTarget.Custom && exePath.Length > 0 && !File.Exists(exePath))
            {
                MessageBox.Show(this,
                    $"{AppSettings.CodecNames[codec]} 的播放器路径不存在：\n{exePath}",
                    "路径无效", MessageBoxButton.OK, MessageBoxImage.Warning);
                return;
            }
            _settings.Rules[codec] = new CodecRule
            {
                Target = target,
                ExePath = exePath,
                Arguments = string.IsNullOrWhiteSpace(row.Args.Text) ? "\"{file}\"" : row.Args.Text
            };
        }

        // 自动填充：用户配置了自定义播放器时，所有「未配置」的编码自动跟随该播放器
        var donor = _settings.Rules.Values.FirstOrDefault(r =>
            r.Target == PlayerTarget.Custom && !string.IsNullOrWhiteSpace(r.ExePath) && File.Exists(r.ExePath));
        if (donor != null)
        {
            int filled = 0;
            foreach (var r in _settings.Rules.Values)
                if (r.Target == PlayerTarget.Unconfigured)
                {
                    r.Target = PlayerTarget.Custom;
                    r.ExePath = donor.ExePath;
                    r.Arguments = donor.Arguments;
                    filled++;
                }
            if (filled > 0)
                ScanStatusText.Text = $"已自动将 {filled} 个未配置编码设为 {Path.GetFileNameWithoutExtension(donor.ExePath)}";
        }

        _settings.Save();
        DialogResult = true;
        Close();
    }

    private void Reset_Click(object sender, RoutedEventArgs e)
    {
        if (MessageBox.Show(this,
                "确定恢复默认？\n\nH.264 / WMV → 电影和电视；其余编码（电影和电视无法播放）→ 未配置，打开时再选择播放器。",
                "恢复默认", MessageBoxButton.YesNo, MessageBoxImage.Question) != MessageBoxResult.Yes)
            return;
        _settings.Rules.Clear();
        _settings.EnsureDefaults();
        BuildRows();
    }

    // ---------- 系统集成 ----------

    private void RefreshIntegrationStatus()
    {
        bool reg = ShellIntegration.IsDefaultRegistered();
        DefaultStatusText.Text = reg ? "状态：已注册（可在系统「默认应用」中选择本程序）" : "状态：未注册";
        UnregDefaultBtn.IsEnabled = reg;

        bool thumb = ShellIntegration.IsThumbInstalled();
        ThumbStatusText.Text = (thumb ? "状态：已安装。" : "状态：未安装。") +
            (ShellIntegration.ThumbFilesPresent ? "" : " 未找到 Thumb 组件目录。") +
            " 若封面未刷新，请重启资源管理器或注销后重新登录。";
        InstallThumbBtn.IsEnabled = ShellIntegration.ThumbFilesPresent && !thumb;
        UninstallThumbBtn.IsEnabled = thumb;
    }

    private void RegisterDefault_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            ShellIntegration.RegisterDefault();
            RefreshIntegrationStatus();
            MessageBox.Show(this,
                "注册完成！接下来系统会打开「默认应用」设置页：\n\n" +
                "方式一（推荐）：在列表中找到「编码路由播放器」，点击后选择要接管的视频格式；\n" +
                "方式二：按文件类型指定默认应用，将 .mp4/.mkv 等设为「编码路由播放器」。\n\n" +
                "也可以不设为全局默认，仅在文件右键「打开方式」中使用本程序。",
                "设为默认打开方式", MessageBoxButton.OK, MessageBoxImage.Information);
            ShellIntegration.OpenDefaultAppsSettings();
        }
        catch (Exception ex)
        {
            MessageBox.Show(this, "注册失败: " + ex.Message, "错误", MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    private void UnregisterDefault_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            ShellIntegration.UnregisterDefault();
            RefreshIntegrationStatus();
        }
        catch (Exception ex)
        {
            MessageBox.Show(this, "取消注册失败: " + ex.Message, "错误", MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    private void InstallThumb_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            ShellIntegration.InstallThumbnails();
            RefreshIntegrationStatus();
            MessageBox.Show(this,
                "缩略图扩展已安装。资源管理器将优先显示视频内嵌封面，无封面时由系统抽取视频帧。\n\n" +
                "若图标没有立即变化，请重启资源管理器（任务管理器 → Windows 资源管理器 → 重新启动）。",
                "安装成功", MessageBoxButton.OK, MessageBoxImage.Information);
        }
        catch (Exception ex)
        {
            MessageBox.Show(this, "安装失败: " + ex.Message, "错误", MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }

    private void UninstallThumb_Click(object sender, RoutedEventArgs e)
    {
        try
        {
            ShellIntegration.UninstallThumbnails();
            RefreshIntegrationStatus();
        }
        catch (Exception ex)
        {
            MessageBox.Show(this, "卸载失败: " + ex.Message, "错误", MessageBoxButton.OK, MessageBoxImage.Error);
        }
    }
}