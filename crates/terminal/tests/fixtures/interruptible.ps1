# A long-running program that Control+C can stop, for the Windows interrupt test.
# A CI runner may start its processes with Control+C ignored, and children inherit that. An app started from the desktop does not have
# it, so it is switched back on here before the program that waits is started.
$ErrorActionPreference = 'Stop'
Add-Type -Namespace Smoke -Name Console -MemberDefinition '[DllImport("kernel32.dll")] public static extern bool SetConsoleCtrlHandler(System.IntPtr handler, bool add);'
[void][Smoke.Console]::SetConsoleCtrlHandler([System.IntPtr]::Zero, $false)
# Its output shows that it is running, so the test does not press the key too early.
ping.exe -n 60 127.0.0.1
