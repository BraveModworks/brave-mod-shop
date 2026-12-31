param([string]$Action, [string]$Value)
$ErrorActionPreference = 'Stop'
Add-Type @'
using System; using System.Text; using System.Runtime.InteropServices;
public static class W {
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindow(string c, string t);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr p, IntPtr a, string c, string t);
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr h, int id);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, string l);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint x, uint y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int c);
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int t, bool p);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint a, int u, IntPtr p, uint f);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  [StructLayout(LayoutKind.Sequential)] public struct N { public uint Size; public IntPtr Window; public uint Id; public Guid Guid; }
  [DllImport("shell32.dll")] static extern int Shell_NotifyIconGetRect(ref N n, out R r);
  // Where Windows shows the icon: its place, or the arrow while it is hidden behind that.
  public static int Icon(IntPtr h, uint id, out R r) { var n = new N { Window = h, Id = id }; n.Size = (uint)Marshal.SizeOf(n); return Shell_NotifyIconGetRect(ref n, out r); }
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint p);
  public static uint Owner(IntPtr h) { uint p; GetWindowThreadProcessId(h, out p); return p; }
  [DllImport("user32.dll", EntryPoint="SendMessageW")] public static extern IntPtr Ask(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern int GetMenuItemCount(IntPtr m);
  [DllImport("user32.dll", CharSet=CharSet.Unicode)] public static extern int GetMenuString(IntPtr m, uint i, StringBuilder s, int n, uint f);
  [DllImport("user32.dll")] public static extern bool GetMenuItemRect(IntPtr h, IntPtr m, uint i, out R r);
}
'@
function Window { (Get-Process brave -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1).MainWindowHandle }
if ($Action -eq 'visible') { [W]::IsWindowVisible([W]::FindWindow([NullString]::Value, 'BraveModworks'))
} elseif ($Action -eq 'rect') {
  $h = Window; if (!$h) { 'no window'; exit 0 }
  $r = New-Object W+R; [void][W]::GetWindowRect($h, [ref]$r); "$($r.L),$($r.T),$($r.Rt),$($r.B) maximised=$([W]::IsZoomed($h)) dpi=$([W]::GetDpiForWindow($h))"
} elseif ($Action -eq 'maximise') { $h = Window; [void][W]::ShowWindow($h, 3); 'maximised'
} elseif ($Action -eq 'answer') {
  $h = Window; if (!$h) { 'nothing to answer'; exit 0 }
  $r = New-Object W+R; [void][W]::GetWindowRect($h, [ref]$r)
  # "Close all" in Brave's question, which is centered near the top of the window.
  [void][W]::SetCursorPos([int](($r.L + $r.Rt) / 2) + 16, [Math]::Max($r.T, 0) + 249); Start-Sleep -Milliseconds 80
  [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 40; [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); 'clicked'
} elseif ($Action -eq 'scale') {
  "scale: $([W]::SystemParametersInfo(0x9F, [int]$Value, [IntPtr]::Zero, 1))"; Start-Sleep -Seconds 4
} elseif ($Action -eq 'pick') {
  $dialog = [W]::FindWindow('#32770', 'Open')
  if ($dialog -eq [IntPtr]::Zero) { 'no dialog'; exit 0 }
  $box = [W]::GetDlgItem($dialog, 1148)
  $edit = [W]::FindWindowEx([W]::FindWindowEx($box, [IntPtr]::Zero, 'ComboBox', $null), [IntPtr]::Zero, 'Edit', $null)
  if ($edit -eq [IntPtr]::Zero) { "no file name field (box $box)"; exit 0 }
  [void][W]::SendMessage($edit, 0x000C, [IntPtr]::Zero, $Value)
  Start-Sleep -Milliseconds 400
  [void][W]::PostMessage($dialog, 0x0111, [IntPtr]1, [W]::GetDlgItem($dialog, 1))
  'picked'
} elseif ($Action -eq 'close') {
  $p = Get-Process brave | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1
  [void][W]::SetForegroundWindow($p.MainWindowHandle); [void]$p.CloseMainWindow(); Start-Sleep -Seconds 2
  # Brave asks "Close all tabs?" with "Close all" selected.
  if (Get-Process brave -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0) { (New-Object -ComObject WScript.Shell).SendKeys('{ENTER}'); 'answered the question' } else { 'closed' }
} elseif ($Action -eq 'tray') {
  # Clicks the real icon, next to the clock or behind the arrow.
  function Click($r, $right) { $x = [int](($r.L + $r.Rt) / 2); $y = [int](($r.T + $r.B) / 2); [void][W]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 250
    $d, $u = if ($right) { 8, 16 } else { 2, 4 }; [W]::mouse_event($d, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [W]::mouse_event($u, 0, 0, 0, [UIntPtr]::Zero); "clicked $x,$y" }
  $none = [NullString]::Value; $right = $Value -eq 'right'; $me = (Get-Process BraveModworks | Select-Object -First 1).Id
  $owner = [IntPtr]::Zero; do { $owner = [W]::FindWindowEx([IntPtr]::Zero, $owner, 'tray_icon_app', $none) } while ($owner -ne [IntPtr]::Zero -and [W]::Owner($owner) -ne $me)
  $area = [W]::FindWindowEx([W]::FindWindow('Shell_TrayWnd', $none), [IntPtr]::Zero, 'TrayNotifyWnd', $none)
  $button = [W]::FindWindowEx($area, [IntPtr]::Zero, 'Button', $none); $arrow = New-Object W+R; [void][W]::GetWindowRect($button, [ref]$arrow)
  $box = [W]::FindWindow('NotifyIconOverflowWindow', $none)
  function Open { if (![W]::IsWindowVisible($box)) { [void](Click $arrow $false); Start-Sleep -Milliseconds 1200 } }
  function Place { $r = New-Object W+R; $hr = [W]::Icon($owner, 1, [ref]$r); $script:tried += ' 0x{0:x}' -f $hr
    if ($hr -eq 0 -and $r.Rt -gt $r.L -and !($r.T -ge $arrow.T - 4 -and $r.L -ge $arrow.L - 4 -and $r.Rt -le $arrow.Rt + 4)) { $r } }
  $script:tried = "icon window $owner, arrow $($arrow.L),$($arrow.T),$($arrow.Rt),$($arrow.B), lookups"
  $icon = Place; if ($icon) { "next to the clock: $(Click $icon $right) ($tried)"; exit 0 }
  Open; $icon = Place; if ($icon) { "behind the arrow: $(Click $icon $right) ($tried)"; exit 0 }
  # Try each icon behind the arrow until this manager reacts.
  $bar = [W]::FindWindowEx($box, [IntPtr]::Zero, 'ToolbarWindow32', $none); $count = [int][W]::Ask($bar, 0x0418, [IntPtr]::Zero, [IntPtr]::Zero)
  $size = [int64][W]::Ask($bar, 0x043A, [IntPtr]::Zero, [IntPtr]::Zero); $w = $size -band 0xFFFF; $t = ($size -shr 16) -band 0xFFFF
  $r = New-Object W+R; [void][W]::GetWindowRect($bar, [ref]$r); $tried += "; $count icons of ${w}x$t in $($r.L),$($r.T),$($r.Rt),$($r.B)"
  if (!$w -or !$t) { throw "no icons behind the arrow ($tried)" }
  $columns = [Math]::Max(1, [Math]::Floor(($r.Rt - $r.L) / $w))
  for ($i = 0; $i -lt $count; $i++) {
    Open; $c = New-Object W+R; $c.L = $r.L + ($i % $columns) * $w; $c.Rt = $c.L + $w; $c.T = $r.T + [Math]::Floor($i / $columns) * $t; $c.B = $c.T + $t
    $did = Click $c $right; Start-Sleep -Milliseconds 1200
    $ok = if ($right) { $m = [W]::FindWindow('#32768', $none); $m -ne [IntPtr]::Zero -and [W]::Owner($m) -eq $me } else { [W]::IsWindowVisible([W]::FindWindow($none, 'BraveModworks')) }
    if ($ok) { "behind the arrow, icon $($i + 1): $did ($tried)"; exit 0 }
    (New-Object -ComObject WScript.Shell).SendKeys('{ESC}'); Start-Sleep -Milliseconds 400
  }
  throw "no icon reacted ($tried)"
} elseif ($Action -eq 'menu') {
  $h = [W]::FindWindow('#32768', [NullString]::Value); if ($h -eq [IntPtr]::Zero) { throw 'no menu' }
  $menu = [W]::Ask($h, 0x01E1, [IntPtr]::Zero, [IntPtr]::Zero); $count = [W]::GetMenuItemCount($menu)
  $names = @(for ($i = 0; $i -lt $count; $i++) { $t = New-Object Text.StringBuilder 200; [void][W]::GetMenuString($menu, $i, $t, 200, 0x400); $t.ToString() })
  $at = [Array]::IndexOf($names, $Value); if ($at -lt 0) { throw "no such item in: $($names -join ' | ')" }
  $r = New-Object W+R; if (![W]::GetMenuItemRect([IntPtr]::Zero, $menu, $at, [ref]$r)) { throw 'no place for the item' }
  [void][W]::SetCursorPos([int](($r.L + $r.Rt) / 2), [int](($r.T + $r.B) / 2)); Start-Sleep -Milliseconds 300
  [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 60; [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); "items: $($names -join ' | ')"
} elseif ($Action -eq 'drag') {
  # Holds one tab over another: "fromX,toX". The mod makes a stack of them.
  $h = Window; [void][W]::SetForegroundWindow($h); Start-Sleep -Milliseconds 500; $r = New-Object W+R; [void][W]::GetWindowRect($h, [ref]$r)
  $from, $to = $Value -split ',' | % { [int]$_ }; $y = [Math]::Max($r.T, 0) + 22
  [void][W]::SetCursorPos($from, $y); Start-Sleep -Milliseconds 200; [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150
  for ($i = 1; $i -le 40; $i++) { [void][W]::SetCursorPos([int]($from + ($to - $from) * $i / 40), $y); [W]::mouse_event(1, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 15 }
  Start-Sleep -Milliseconds 1800; [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); "dragged $from to $to at y=$y"
} elseif ($Action -eq 'nudge') {
  $p = Get-Process brave -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1
  if (!$p) { 'no window yet'; exit 0 }
  $r = New-Object W+R; [void][W]::GetWindowRect($p.MainWindowHandle, [ref]$r)
  [void][W]::MoveWindow($p.MainWindowHandle, $r.L, $r.T, $r.Rt - $r.L - 40, $r.B - $r.T, $true); Start-Sleep -Milliseconds 300
  [void][W]::MoveWindow($p.MainWindowHandle, $r.L, $r.T, $r.Rt - $r.L, $r.B - $r.T, $true)
  "resized $($r.Rt - $r.L)x$($r.B - $r.T)"
} elseif ($Action -eq 'click-tabs') {
  $p = Get-Process brave | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1
  [void][W]::ShowWindow($p.MainWindowHandle, 3); [void][W]::SetForegroundWindow($p.MainWindowHandle); Start-Sleep -Milliseconds 700
  $r = New-Object W+R; [void][W]::GetWindowRect($p.MainWindowHandle, [ref]$r)
  $y = [Math]::Max($r.T, 0) + 22; $end = [DateTime]::Now.AddSeconds([int]$Value); $n = 0
  while ([DateTime]::Now -lt $end) { foreach ($x in 110, 300) {
    [void][W]::SetCursorPos($x, $y); [W]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 8
    [W]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 8; $n++ } }
  "$n clicks at y=$y, window $($r.L),$($r.T),$($r.Rt),$($r.B)"
}
