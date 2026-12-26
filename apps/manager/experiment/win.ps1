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
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SystemParametersInfo(uint a, int u, IntPtr p, uint f);
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
}
'@
function Window { (Get-Process brave -ErrorAction SilentlyContinue | Where-Object MainWindowHandle -ne 0 | Select-Object -First 1).MainWindowHandle }
if ($Action -eq 'rect') {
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
