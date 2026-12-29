$ErrorActionPreference='Stop'
$root='C:\Users\Public\Desktop\DualContext'
$src='N:\deploy\dualcontext\sources'
$dest="$root\source-cache"
$mapping=Get-SmbGlobalMapping -LocalPath 'N:'
if($mapping.RemotePath -ne '\\192.168.0.13\file-station'){throw 'Unexpected NAS mapping'}
$projects=@('bsidesoft','clauding','codebase-memory-mcp','codexmcp','p4system','pdfgpu','pdfit')
foreach($p in @($root,$dest)){
    $dir=Get-Item -LiteralPath $p
    if(!$dir.PSIsContainer -or ($dir.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Invalid cache location'}
}
foreach($name in $projects){
    $from=Get-Item -LiteralPath "$src\$name"
    if(!$from.PSIsContainer -or ($from.Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Invalid source'}
    if(!(Get-ChildItem -LiteralPath $from.FullName -File|Select-Object -First 1)){throw 'Source not ready'}
}
foreach($name in $projects){
    $to="$dest\$name"
    if((Test-Path -LiteralPath $to) -and ((Get-Item -LiteralPath $to).Attributes -band [IO.FileAttributes]::ReparsePoint)){throw 'Invalid target'}
    & "$env:SystemRoot\System32\robocopy.exe" "$src\$name" $to /E /PURGE /COPY:DAT /DCOPY:T /XJ /FFT /MT:4 /R:1 /W:2 /NFL /NDL /NP /NJH /NJS
    if($LASTEXITCODE -ge 8){throw "Source copy failed for $name"}
}
[IO.File]::WriteAllText("$root\logs\source-sync.ok",[DateTime]::UtcNow.ToString('o'))
exit 0