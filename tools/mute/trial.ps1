# Tries the look at the mute button with made-up pages: a browser with a profile of its own, on a desktop that nobody sees.
# No network, no real call, no microphone. First: cargo test --release -p drift-island --no-run
param([Parameter(Mandatory)] [string] $test, [Parameter(Mandatory)] [string] $browser, [Parameter(Mandatory)] [string] $room)
$ErrorActionPreference = 'Stop'
Add-Type -TypeDefinition @'
using System; using System.Runtime.InteropServices; using System.Text;
public static class Away {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct SI { public int cb; public string r, desktop, title; public int x, y, cx, cy, a, b, c, flags; public short show, r2; public IntPtr r3, i, o, e; }
    [StructLayout(LayoutKind.Sequential)] struct PI { public IntPtr process, thread; public int pid, tid; }
    [DllImport("user32", CharSet = CharSet.Unicode, SetLastError = true)] static extern IntPtr CreateDesktopW(string n, IntPtr a, IntPtr b, int f, uint access, IntPtr s);
    [DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool CreateProcessW(string a, StringBuilder c, IntPtr p, IntPtr t, bool inherit, int flags, IntPtr env, string dir, ref SI si, out PI pi);
    [DllImport("kernel32", CharSet = CharSet.Unicode)] static extern IntPtr CreateJobObjectW(IntPtr a, string n);
    [DllImport("kernel32")] static extern bool AssignProcessToJobObject(IntPtr j, IntPtr p);
    [DllImport("kernel32")] static extern bool TerminateJobObject(IntPtr j, int c);
    [DllImport("kernel32")] static extern uint ResumeThread(IntPtr t);
    [DllImport("kernel32")] static extern uint WaitForSingleObject(IntPtr h, uint ms);
    [DllImport("kernel32")] static extern bool GetExitCodeProcess(IntPtr h, out int c);
    [DllImport("kernel32")] static extern bool QueryInformationJobObject(IntPtr j, int c, long[] info, int n, IntPtr r);
    public static IntPtr Job() { return CreateJobObjectW(IntPtr.Zero, null); }
    public static void Desk(string n) { if (CreateDesktopW(n, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000, IntPtr.Zero) == IntPtr.Zero) throw new Exception("desktop"); }
    public static IntPtr Start(IntPtr job, string desk, string line) {
        var si = new SI { desktop = desk }; si.cb = Marshal.SizeOf(si); PI pi;
        if (!CreateProcessW(null, new StringBuilder(line), IntPtr.Zero, IntPtr.Zero, false, 0x08000004, IntPtr.Zero, null, ref si, out pi)) throw new Exception("start " + Marshal.GetLastWin32Error());
        AssignProcessToJobObject(job, pi.process); ResumeThread(pi.thread); return pi.process;
    }
    // ms of processor time of everything in the job
    public static long Cpu(IntPtr job) { var a = new long[6]; QueryInformationJobObject(job, 1, a, 48, IntPtr.Zero); return (a[0] + a[1]) / 10000; }
    public static int Wait(IntPtr p, uint ms) { int c; return WaitForSingleObject(p, ms) == 0 && GetExitCodeProcess(p, out c) ? c : -1; }
    public static void End(IntPtr job) { TerminateJobObject(job, 1); }
}
'@
$name = [IO.Path]::GetFileNameWithoutExtension($browser)
$own = Join-Path $room $name
New-Item -ItemType Directory -Force $own | Out-Null
$bar = { param($buttons) '<div style="position:fixed;bottom:10px;left:10px">' + ($buttons -join ' ') + '</div>' }
$b = { param($label) "<button aria-label=`"$label`">o</button>" }
$switch = { param($on) "<button role=`"switch`" aria-checked=`"$on`" aria-label=`"Mute`">o</button>" }
$pages = [ordered]@{
    'T_Teams_muted_' = & $bar @((& $b 'Unmute mic (Ctrl+Shift+M)'), (& $b 'Leave (Ctrl+Shift+H)'))
    'T_Teams_open_' = & $bar @((& $b 'Mute mic (Ctrl+Shift+M)'), (& $b 'Leave (Ctrl+Shift+H)'))
    'T_Slack_muted_' = & $bar @((& $b 'Unmute'), (& $b 'Leave'))
    'T_Slack_open_' = (& $b 'Unmute') + (& $bar @((& $b 'Mute'), (& $b 'Leave')))
    'T_Slack_none_' = (& $b 'Unmute') + (& $bar @((& $b 'Mute #general'), (& $b 'Leave')))
    'T_Zoom_muted_' = & $bar @((& $b 'Unmute, currently muted, Alt+A'), (& $b 'Leave'))
    'T_WhatsApp_muted_' = & $bar @((& $b 'Unmute microphone'), (& $b 'End call'))
    'T_WhatsApp_none_' = & $bar @((& $b 'Mute notifications'), (& $b 'End call'))
    'T_Discord_muted_' = & $bar @((& $switch 'true'), (& $b 'Disconnect'))
    'T_Discord_open_' = & $bar @((& $switch 'false'), (& $b 'Disconnect'))
    'T_Signal_open_' = & $bar @((& $b 'Mute mic'), (& $b 'End'))
    'T_Jitsi Meet_muted_' = & $bar @((& $b 'Unmute microphone'), (& $b 'Leave the meeting'))
    # As heavy as a real one: 3000 parts, and captions that change five times in a second.
    'Meet - abc-defg-hij' = ('<p>a <button>x</button></p>' * 1500) + '<p id="c"></p>' + (& $bar @('<button id="m" aria-label="Turn off microphone (ctrl + d)">o</button>', (& $b 'Leave call'))) + '<script>let n=0;setInterval(()=>c.textContent="word "+n++,200);setInterval(()=>m.ariaLabel=m.ariaLabel.includes("off")?"Turn on microphone (ctrl + d)":"Turn off microphone (ctrl + d)",6000)</script>'
}
$desk = "mute-trial-$name"
[Away]::Desk($desk)
$job = [Away]::Job(); $ours = [Away]::Job()
try {
    $i = 0
    $start = { param($urls) [void][Away]::Start($job, $desk, "`"$browser`" --user-data-dir=`"$own\profile`" --no-first-run --no-default-browser-check --disable-sync --disable-extensions --disable-background-networking --disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows --host-resolver-rules=`"MAP * ~NOTFOUND`" --new-window $urls") }
    $page = { param($file, $title, $body) $file = Join-Path $own $file; [IO.File]::WriteAllText($file, "<!doctype html><meta charset=utf-8><title>$title</title>$body"); '"file:///' + $file.Replace('\', '/') + '"' }
    foreach ($p in $pages.GetEnumerator()) {
        $url = & $page "$i.html" $p.Key $p.Value; $i++
        & $start $url
        Start-Sleep -Milliseconds $(if ($i -eq 1) { 3000 } else { 300 })
    }
    # The call in a tab behind the one in front, and a window without it.
    & $start "$(& $page 'yes.html' 'T_Tab_yes_' 'x') $(& $page 'behind.html' 'Meet - xyz-wxyz-abc' 'x')"
    & $start "$(& $page 'no.html' 'T_Tab_no_' '<div role=tablist><div role=tab>Meet - in-the-page</div></div>') $(& $page 'home.html' 'Google Meet' 'x')"
    # The one of the call is the last. 60 tabs have room in the row, of 100 the browser lists about 67.
    $some = 1..58 | ForEach-Object { & $page "many$_.html" "Page $_" 'x' }
    & $start "$(& $page 'sixty.html' 'T_Tab_yes_60_' 'x') $some $(& $page 'last60.html' 'Meet - six-ty00-abc' 'x')"
    $many = 1..98 | ForEach-Object { & $page "many$_.html" "Page $_" 'x' }
    & $start "$(& $page 'hundred.html' 'T_Tab_yes_100_' 'x') $many $(& $page 'last.html' 'Meet - hun-dred-abc' 'x')"
    Start-Sleep 10
    $a = [Away]::Cpu($job); Start-Sleep 12; $calm = ([Away]::Cpu($job) - $a) / 12
    $out = Join-Path $own 'out.txt'
    $p = [Away]::Start($ours, $desk, "cmd /c `"`"$test`" --ignored --exact watch::muted::tests::the_buttons_of_test_pages --nocapture > `"$out`" 2>&1`"")
    Start-Sleep 20
    $a = [Away]::Cpu($job); $o = [Away]::Cpu($ours); Start-Sleep 12
    $busy = ([Away]::Cpu($job) - $a) / 12; $our = ([Away]::Cpu($ours) - $o) / 12
    $code = [Away]::Wait($p, 30000)
    Get-Content $out | Where-Object { $_.Trim() }
    '{0}: exit {1}; processor time, ms per second: browser before {2:n1}, while we look {3:n1}, our side {4:n1}' -f $name, $code, $calm, $busy, $our
} finally { [Away]::End($ours); [Away]::End($job) }
