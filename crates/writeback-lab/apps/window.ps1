# pwsh -File window.ps1 <jupen.exe 的完整路径> [图标存成 png]
# pwsh -File window.ps1 <jupen.exe 的完整路径> -Press <按钮名字>   只点这个按钮
# pwsh -File window.ps1 <jupen.exe 的完整路径> -Shown          只看设置窗口开着没有
# 看它的设置窗口：任务栏图标是不是自己的，“装在哪个盘”点了有没有弹出选文件夹的窗口。弹出来就取消，什么也不搬。
param([Parameter(Mandatory)][string]$Program, [string]$Save, [string]$Press, [switch]$Shown)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
Add-Type -Namespace Z -Name W -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
[DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
'@
$ids = @(Get-Process jupen -ErrorAction Ignore | Where-Object Path -eq $Program | ForEach-Object Id)
$A = [Windows.Automation.AutomationElement]
$scope = [Windows.Automation.TreeScope]
function Find-Window([scriptblock]$Test) {
    foreach ($id in $ids) {
        $mine = [Windows.Automation.PropertyCondition]::new($A::ProcessIdProperty, $id)
        foreach ($w in $A::RootElement.FindAll($scope::Children, $mine)) {
            if (& $Test $w) { return $w }
            # 选文件夹的窗口挂在设置窗口下面。
            foreach ($c in $w.FindAll($scope::Children, [Windows.Automation.PropertyCondition]::new($A::ControlTypeProperty, [Windows.Automation.ControlType]::Window))) { if (& $Test $c) { return $c } }
        }
    }
}
# 没有显卡的机器上，开第一个窗口要十来秒。
function Wait-For([scriptblock]$What) { foreach ($i in 1..300) { $got = & $What; if ($got) { return $got }; Start-Sleep -Milliseconds 100 } }
$button = $null
if ($Press) {
    # 可能同时开着几个窗口，也可能刚启动，每次都重新找。
    $named = [Windows.Automation.PropertyCondition]::new($A::NameProperty, $Press)
    $button = Wait-For {
        $script:ids = @(Get-Process jupen -ErrorAction Ignore | Where-Object Path -eq $Program | ForEach-Object Id)
        foreach ($id in $ids) { foreach ($w in $A::RootElement.FindAll($scope::Children, [Windows.Automation.PropertyCondition]::new($A::ProcessIdProperty, $id))) { $found = $w.FindFirst($scope::Descendants, $named); if ($found) { return $found } } }
    }
    if ($button) { $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke() }
    @{ pressed = [bool]$button } | ConvertTo-Json -Compress
    exit
}
# 只认设置窗口：没开着时，还有一个系统用的看不见的窗口，也算在它名下。
$settings = { param($w) $w.Current.Name -like 'Jupen*' -and $w.Current.ClassName -ne '#32770' -and $w.Current.BoundingRectangle.Width -gt 300 }
if ($Shown) { @{ shown = [bool](Find-Window $settings) } | ConvertTo-Json -Compress; exit }
$window = Wait-For { Find-Window $settings }
$icon = [IntPtr]::Zero
if ($window) {
    $h = [IntPtr]$window.Current.NativeWindowHandle
    $icon = [Z.W]::SendMessage($h, 0x7F, [IntPtr]1, [IntPtr]::Zero)
    if ($Save -and $icon -ne [IntPtr]::Zero) { $i = [Drawing.Icon]::FromHandle($icon); $i.ToBitmap().Save($Save) }
    $button = Wait-For { $window.FindAll($scope::Descendants, [Windows.Automation.Condition]::TrueCondition) | Where-Object { $_.Current.Name -like '装在*' } | Select-Object -First 1 }
}
$dialog = $null
if ($button) {
    $button.GetCurrentPattern([Windows.Automation.InvokePattern]::Pattern).Invoke()
    $dialog = Wait-For { Find-Window { param($w) $w.Current.ClassName -eq '#32770' } }
    if ($dialog) { [void][Z.W]::PostMessage([IntPtr]$dialog.Current.NativeWindowHandle, 0x111, [IntPtr]2, [IntPtr]::Zero) }
}
@{ window = [bool]$window; icon = $icon -ne [IntPtr]::Zero; button = [bool]$button; dialog = [bool]$dialog; title = $(if ($dialog) { try { $dialog.Current.Name } catch { '' } }) } | ConvertTo-Json -Compress -EscapeHandling EscapeNonAscii
