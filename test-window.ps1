Set-Location $PSScriptRoot
Add-Type -AssemblyName System.Windows.Forms
$f=New-Object System.Windows.Forms.Form
$f.Text='LiveBypass · Prueba de ventana'
$f.ClientSize=New-Object System.Drawing.Size(640,360)
$f.BackColor=[Drawing.Color]::Teal
try{
$f.Show()
[Windows.Forms.Application]::DoEvents()
$h=$f.Handle.ToInt64()

$g=New-Object System.Windows.Forms.Form
$g.Text="Ventana 2"
$g.BackColor=[Drawing.Color]::Red
$g.Show()
$env:STUDIO_WINDOW_0=$h
$env:STUDIO_WINDOW_1=$g.Handle.ToInt64()
$env:Path="$PWD\vendor\mingw64\bin;$env:Path"
$p=Start-Process cargo -ArgumentList '+stable-x86_64-pc-windows-gnu test --release --locked window_switch -- --ignored --nocapture' -PassThru -WindowStyle Hidden -RedirectStandardError wt.log -RedirectStandardOutput wt-out.log
while(!$p.HasExited){[Windows.Forms.Application]::DoEvents();Start-Sleep -Milliseconds 25}
Get-Content wt.log -Tail 15; Get-Content wt-out.log -Tail 10; exit $p.ExitCode
}finally{$g.Dispose();$f.Dispose()}
