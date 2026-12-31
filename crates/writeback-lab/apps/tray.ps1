# pwsh tray.ps1 <jupen.exe>：真的去点托盘图标、菜单、「开机」和换快捷键，在设置里说一句、按住说一句。
# 用测试版自己的图标名「Jupen 测试」和启动项 app.jupen.test，不碰正在用的朱批。会动鼠标，约一分钟。
param([Parameter(Mandatory)][string]$App, [string]$Shot)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -Namespace Z -Name U -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
[DllImport("user32.dll")] public static extern bool GetCursorPos(out System.Drawing.Point p);
[DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
[DllImport("user32.dll")] public static extern void keybd_event(byte k, byte s, uint f, UIntPtr e);
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr h, int id, uint m, uint k);
[DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr h, int id);
[DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr c);
[StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Right, B; }
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string c, string n);
[DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
[DllImport("user32.dll")] public static extern IntPtr SendMessageW(IntPtr h, uint m, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern int GetMenuItemCount(IntPtr m);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetMenuStringW(IntPtr m, uint i, System.Text.StringBuilder s, int n, uint f);
[DllImport("user32.dll")] public static extern bool GetMenuItemRect(IntPtr h, IntPtr m, uint i, out R r);
'@ -ReferencedAssemblies System.Drawing.Primitives
[void][Z.U]::SetProcessDpiAwarenessContext([IntPtr]-4)

$A = [System.Windows.Automation.AutomationElement]; $T = [System.Windows.Automation.TreeScope]
$root = $A::RootElement; $run = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'; $entry = 'app.jupen.test'
$script:bad = 0; $explorer = (Get-Process explorer).Id
function Say([bool]$ok, [string]$what) { if (!$ok) { $script:bad++ }; "$($ok ? '通过' : '失败')  $what" }
function Wait-For([scriptblock]$check, [int]$ms = 4000) { $end = [Environment]::TickCount64 + $ms; do { $got = try { & $check } catch { $null }; if ($got) { return $got }; Start-Sleep -Milliseconds 80 } while ([Environment]::TickCount64 -lt $end) }
function Where-Is($property, $value) { [System.Windows.Automation.PropertyCondition]::new($property, $value) }
function Find-Icon {
  # 图标可能在任务栏上，也可能收在小箭头里。
  foreach ($class in 'Shell_TrayWnd', 'TopLevelWindowForOverflowXamlIsland') {
    foreach ($bar in $root.FindAll($T::Children, (Where-Is $A::ClassNameProperty $class))) {
      foreach ($one in $bar.FindAll($T::Descendants, (Where-Is $A::ControlTypeProperty ([System.Windows.Automation.ControlType]::Button)))) {
        if ($one.Current.Name -like 'Jupen 测试*' -and !$one.Current.IsOffscreen) { return $one }
      }
    }
  }
}
function Open-Icon {
  $icon = Find-Icon
  if (!$icon) {
    $bar = $root.FindFirst($T::Children, (Where-Is $A::ClassNameProperty 'Shell_TrayWnd'))
    $arrow = $bar.FindAll($T::Descendants, (Where-Is $A::ControlTypeProperty ([System.Windows.Automation.ControlType]::Button))) | Where-Object { $_.Current.Name -match '隐藏的图标|hidden icons' } | Select-Object -First 1
    if ($arrow) { Click $arrow; $icon = Wait-For { Find-Icon } }
  }
  $icon
}
function Click($element, [switch]$Right) {
  # 找不到就停，绝不能点到别的地方去。
  if (!$element) { throw '要点的东西没找到' }
  # 小箭头里的面板有动画，等位置停下来。
  do { $r = $element.Current.BoundingRectangle; Start-Sleep -Milliseconds 150 } while ($r -ne $element.Current.BoundingRectangle)
  if ($r.IsEmpty -or $r.Width -lt 4) { throw '要点的东西不在屏幕上' }
  if ($A::FromPoint([System.Windows.Point]::new($r.X + $r.Width / 2, $r.Y + $r.Height / 2)).Current.ProcessId -notin $p.Id, $explorer) { throw '要点的地方被别的窗口挡住了' }
  Press ([System.Windows.Point]::new($r.X + $r.Width / 2, $r.Y + $r.Height / 2)) -Right:$Right
}
function Press($at, [switch]$Right) {
  [void][Z.U]::SetCursorPos([int]$at.X, [int]$at.Y); Start-Sleep -Milliseconds 120
  $down, $up = $Right ? (8, 16) : (2, 4)
  [Z.U]::mouse_event($down, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [Z.U]::mouse_event($up, 0, 0, 0, [UIntPtr]::Zero)
}
function Pick([string]$name) {
  $icon = Open-Icon; if (!$icon) { throw '找不到托盘图标' }
  Click $icon -Right
  # 菜单项在辅助功能里看不到，向系统问它们的位置。0x1E1 是 MN_GETHMENU。
  $spot = Wait-For {
    $popup = [Z.U]::FindWindowW('#32768', $null); $owner = 0; [void][Z.U]::GetWindowThreadProcessId($popup, [ref]$owner)
    if ($owner -ne $p.Id) { return }
    $menu = [Z.U]::SendMessageW($popup, 0x1E1, 0, 0)
    for ($i = 0; $i -lt [Z.U]::GetMenuItemCount($menu); $i++) {
      $text = [System.Text.StringBuilder]::new(100); [void][Z.U]::GetMenuStringW($menu, $i, $text, 100, 0x400)
      $r = New-Object Z.U+R
      if ("$text" -like "$name*" -and [Z.U]::GetMenuItemRect([IntPtr]::Zero, $menu, $i, [ref]$r) -and $r.B -gt $r.T) { return [System.Windows.Point]::new(($r.L + $r.Right) / 2, ($r.T + $r.B) / 2) }
    }
  }
  if (!$spot) { throw "菜单里没有「$name」" }
  Start-Sleep -Milliseconds 200
  if ($A::FromPoint($spot).Current.ProcessId -ne $p.Id) { throw '菜单被别的窗口挡住了' }
  Press $spot
}
function Press-Keys([byte[]]$keys) {
  $owner = 0; [void][Z.U]::GetWindowThreadProcessId([Z.U]::GetForegroundWindow(), [ref]$owner)
  if ($owner -ne $p.Id) { throw '设置窗口不在最前面，不按键' }
  foreach ($k in $keys) { [Z.U]::keybd_event($k, 0, 0, [UIntPtr]::Zero) }
  Start-Sleep -Milliseconds 40; [array]::Reverse($keys)
  foreach ($k in $keys) { [Z.U]::keybd_event($k, 0, 2, [UIntPtr]::Zero) }
}
function Find-Named($window, [string]$name) { $window.FindAll($T::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -like $name } | Select-Object -First 1 }
function Test-Free([uint32]$key, [uint32]$mods = 1) { $free = [Z.U]::RegisterHotKey([IntPtr]::Zero, 77, $mods, $key); if ($free) { [void][Z.U]::UnregisterHotKey([IntPtr]::Zero, 77) }; $free }
function Find-Window { $root.FindAll($T::Children, (Where-Is $A::ProcessIdProperty $p.Id)) | Where-Object { $_.Current.Name -in '朱批', 'Jupen' -and !$_.Current.IsOffscreen -and $_.Current.BoundingRectangle.Height -gt 300 } | Select-Object -First 1 }

# 任务栏按钮上有没有那一笔红：默认图标是蓝白的。给了 -Shot 就把按钮存下来看。
function Test-Feather([string]$save) {
  $bar = $root.FindFirst($T::Children, (Where-Is $A::ClassNameProperty 'Shell_TrayWnd'))
  $b = $bar.FindAll($T::Descendants, (Where-Is $A::ControlTypeProperty ([System.Windows.Automation.ControlType]::Button))) | Where-Object { $_.Current.AutomationId -match [regex]::Escape((Split-Path $App -Leaf)) + '|jupen\.test' } | Select-Object -First 1
  if (!$b) { return $false }
  $r = $b.Current.BoundingRectangle; $image = [System.Drawing.Bitmap]::new([int]$r.Width, [int]$r.Height)
  [System.Drawing.Graphics]::FromImage($image).CopyFromScreen([int]$r.X, [int]$r.Y, 0, 0, $image.Size)
  if ($Shot) { $image.Save($save) }
  $red = 0; for ($x = 0; $x -lt $image.Width; $x++) { for ($y = 0; $y -lt $image.Height; $y++) { $c = $image.GetPixel($x, $y); if ($c.R -gt 190 -and $c.G -lt 100 -and $c.B -lt 90) { $red++ } } }
  $red -gt 10
}

# 全新的系统里还没有这一项。
if (!(Test-Path $run)) { [void](New-Item $run) }
if ((Get-Item $run).GetValueNames() -contains $entry) { throw "启动项里已经有 $entry，先看看是谁留下的" }
$mouse = [System.Drawing.Point]::Empty; [void][Z.U]::GetCursorPos([ref]$mouse)
$App = (Resolve-Path $App).Path
# 上次被中断的话，任务栏里会留下点不动的旧图标，鼠标移上去才消失。
for ($i = 0; $i -lt 6 -and ($old = Open-Icon); $i++) { $r = $old.Current.BoundingRectangle; [void][Z.U]::SetCursorPos([int]($r.X + $r.Width / 2), [int]($r.Y + $r.Height / 2)); Start-Sleep -Milliseconds 500 }
if (Find-Icon) { throw '还有旧图标没清掉' }
$p = Start-Process $App -ArgumentList '--demo', '--tray' -PassThru -RedirectStandardOutput "$env:TEMP\jupen-tray.txt" -WindowStyle Hidden
try {
  $key = Wait-For { if ((Get-Content "$env:TEMP\jupen-tray.txt" -Encoding utf8 -Raw) -match '快捷键 (\d+)') { [uint32]$Matches[1] } } 15000
  Say ($key -gt 0) "启动，快捷键是 Alt $([char]$key)"
  $ready = Wait-For { if ((Get-Content "$env:TEMP\jupen-tray.txt" -Encoding utf8 -Raw) -match '准备好了，启动用了 (\d+)') { $Matches[1] } } 40000
  Say ($null -ne $ready) "准备好了，用了 $ready 毫秒"
  $icon = Wait-For { Open-Icon } 8000
  Say ($null -ne $icon) "托盘里有图标：$($icon.Current.Name)"

  Click $icon
  # 没有显卡的机器上，开第一个窗口要十来秒。
  $window = Wait-For { Find-Window } 30000
  Say ($null -ne $window) '左键点图标，打开设置窗口'
  Say ([bool](Wait-For { Test-Feather "$Shot-bar.png" } 5000)) '任务栏上是朱批的羽毛，不是默认图标'
  if (!$window) { $root.FindAll($T::Children, (Where-Is $A::ProcessIdProperty $p.Id)) | ForEach-Object { "      它的窗口：$($_.Current.Name) $($_.Current.ClassName) $($_.Current.BoundingRectangle) 隐藏 $($_.Current.IsOffscreen)" }; Get-Content "$env:TEMP\jupen-tray.txt" -Encoding utf8; throw '后面的都要用这个窗口，先停' }
  Say ([bool](Wait-For { $A::FocusedElement.Current.Name -eq '说一句，改设置' } 3000)) '窗口一出来，光标就在最下面的框里'
  $switch = Wait-For { $window.FindAll($T::Descendants, [System.Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -like '开机*' } | Select-Object -First 1 }
  Say ($null -ne $switch) '设置里有「开机」'
  Click $switch
  $value = Wait-For { (Get-Item $run).GetValue($entry) }
  Say ($value -eq "`"$App`"") "打开开机启动，登记的是 $value"
  Click $switch
  Say ([bool](Wait-For { (Get-Item $run).GetValueNames() -notcontains $entry })) '再点一下，登记去掉了'

  # Ctrl 加 Shift 是 6，F9 是 0x78。
  Click (Find-Named $window '换快捷键'); Start-Sleep -Milliseconds 300
  Say ([bool](Wait-For { Test-Free $key })) '点快捷键，等新的组合时旧的先让开'
  Press-Keys 0x11, 0x10, 0x78
  Say ([bool](Wait-For { !(Test-Free 0x78 6) })) '按 Ctrl Shift F9，换上了'
  Say ((Test-Free $key) -and [bool](Wait-For { (Open-Icon).Current.Name -like '*Ctrl Shift F9*' })) '旧的还回去了，图标提示也跟着变'
  [void][Z.U]::RegisterHotKey([IntPtr]::Zero, 78, 6, 0x79)
  Click (Find-Named $window '换快捷键'); Start-Sleep -Milliseconds 300
  Press-Keys 0x11, 0x10, 0x79
  Say ([bool](Wait-For { Find-Named $window '没收到*' } 14000)) '按一个被占着的组合，过一会儿说没收到'
  [void][Z.U]::UnregisterHotKey([IntPtr]::Zero, 78)
  Say ([bool](Wait-For { !(Test-Free 0x78 6) })) '原来的快捷键照常占着'
  Click (Find-Named $window '换快捷键'); Start-Sleep -Milliseconds 300
  Press-Keys 0x12, $key
  Say ([bool](Wait-For { !(Test-Free $key) })) "换回 Alt $([char]$key)"
  # 说一句就改：先标红，点头才算，改完还能改回去。
  $box = Find-Named $window '说一句，改设置'
  Say ($null -ne $box) '最下面能说一句'
  Click $box; Start-Sleep -Milliseconds 200
  $box.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).SetValue('日语'); Start-Sleep -Milliseconds 200
  Press-Keys 0x0D
  Say ([bool](Wait-For { Find-Named $window '照改*' })) '说「日语」，标红等着点头'
  Say ([bool](Find-Named $window '写成：英语')) '点头以前没改'
  Start-Sleep -Milliseconds 300; Press-Keys 0x0D
  Say ([bool](Wait-For { Find-Named $window '写成：日语' })) '按 Enter，改了'
  Click (Wait-For { Find-Named $window '改回去' })
  Say ([bool](Wait-For { Find-Named $window '写成：英语' })) '点「改回去」，回到英语'
  # 窗口在最前面时按住快捷键说，字进这个框，不弹纸条。
  $owner = 0; [void][Z.U]::GetWindowThreadProcessId([Z.U]::GetForegroundWindow(), [ref]$owner)
  if ($owner -ne $p.Id) { throw '设置窗口不在最前面，不按键' }
  foreach ($k in 0x12, $key) { [Z.U]::keybd_event([byte]$k, 0, 0, [UIntPtr]::Zero) }
  Start-Sleep -Milliseconds 2500
  foreach ($k in $key, 0x12) { [Z.U]::keybd_event([byte]$k, 0, 2, [UIntPtr]::Zero) }
  Say ([bool](Wait-For { Find-Named $window '这里改不了这个*' } 8000)) '按住快捷键说一句不相干的，说了改不了'
  $heard = (Find-Named $window '说一句，改设置').GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern).Current.Value
  Say ($heard -like '这个需求*') "说的话写在框里：$heard"
  Press-Keys 0x1B; Start-Sleep -Milliseconds 300
  Say ([bool](Find-Window)) '按 Esc 先清空，窗口还在'

  function Get-Used { $p.Refresh(); [int]($p.PrivateMemorySize64 / 1MB) }
  $open = Get-Used
  if ($Shot) {
    [void][Z.U]::SetCursorPos($mouse.X, $mouse.Y); Start-Sleep -Milliseconds 600
    $r = $window.Current.BoundingRectangle; $image = [System.Drawing.Bitmap]::new([int]$r.Width, [int]$r.Height)
    $brush = [System.Drawing.Graphics]::FromImage($image); $brush.CopyFromScreen([int]$r.X, [int]$r.Y, 0, 0, $image.Size); $image.Save($Shot)
  }
  $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern).Close()
  Say ([bool](Wait-For { !(Find-Window) })) '关掉设置窗口'
  Start-Sleep -Milliseconds 500
  Say (!$p.HasExited -and !(Test-Free $key)) '程序还在待命，快捷键还占着'
  Say ([bool](Wait-For { (Get-Used) -lt 60 } 8000)) "关掉设置窗口，内存从 $open MB 回到 $(Get-Used) MB"

  Pick '暂停'
  Say ([bool](Wait-For { Test-Free $key })) '点「暂停」，快捷键让出来了'
  Say ([bool](Wait-For { (Open-Icon).Current.Name -like '*已暂停*' })) '图标提示变成「已暂停」'
  Pick '暂停'
  Say ([bool](Wait-For { !(Test-Free $key) })) '再点一次，快捷键又占上了'
  Pick '设置'
  Say ([bool](Wait-For { Find-Window } 6000)) '点「设置」，窗口又打开了'
  Say ([bool](Wait-For { Test-Feather "$Shot-again.png" } 5000)) '关掉再打开，任务栏上还是朱批的羽毛'
  Pick '退出'
  Say ($p.WaitForExit(5000)) '点「退出」，程序结束了'
  Say ([bool](Wait-For { !(Find-Icon) })) '图标也没了'
} finally {
  if (!$p.HasExited) { $p.Kill() }
  Remove-ItemProperty $run -Name $entry -ErrorAction Ignore
  Remove-Item "$env:TEMP\jupen-tray.txt" -ErrorAction Ignore
  [void][Z.U]::SetCursorPos($mouse.X, $mouse.Y)
}
"失败 $script:bad"
exit [Math]::Min($script:bad, 1)
