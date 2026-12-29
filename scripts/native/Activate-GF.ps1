param(
    [Parameter(Mandatory)][ValidateSet('CheckCandidate','Deploy','Status')][string]$Mode,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{40}$')][string]$Revision,
    [Parameter(Mandatory)][ValidatePattern('^[a-f0-9]{64}$')][string]$Hash
)
$ErrorActionPreference='Stop'
$ProgressPreference='SilentlyContinue'
$d='C:\Users\Public\Desktop\DualContext'
if($env:COMPUTERNAME -ne 'DESKTOP-2G4A3A8' -or (Resolve-Path -LiteralPath $d).Path -ne $d){throw 'Unexpected GF host or root'}
Set-Location -LiteralPath $d
$stage="$d\staging\$Revision"
$binary="$stage\dualcontextrust.exe"
$live="$d\bin\dualcontextrust.exe"
$config="$d\services\DualContextLedger\DualContextLedger.xml"
$services='DualContextWeb','DualContextWorker1','DualContextWorker2','DualContextController','DualContextLedger'
$pg='C:\Services\PostgreSQL\17'
$state="$stage\status.txt"
function Get-Digest($path){(Get-FileHash -Algorithm SHA256 -LiteralPath $path).Hash}
function Mark-State($value){
    [IO.File]::WriteAllText($state,$value)
    Write-Output "$([DateTime]::UtcNow.ToString('o')) $value"
}
function Check-Pg {if($LASTEXITCODE){throw 'PostgreSQL command failed'}}
function Get-Projects {
    $names=psql -XAt -v ON_ERROR_STOP=1 -d dualcontext_control -c "SELECT CASE WHEN migrated THEN 'dc_' ELSE 'dc_rust_' END||id FROM dc_project_registry WHERE state='ready' ORDER BY id"
    Check-Pg
    if(!$names -or ($names|Where-Object {$_ -notmatch '^dc_[a-z0-9_-]+$'})){throw 'Invalid database list'}
    $names
}
function Assert-Idle {
    $count=psql -XAt -v ON_ERROR_STOP=1 -d dualcontext_control -c "SELECT (SELECT count(*) FROM dc_project_registry WHERE state IN ('starting','deleting')) + (SELECT count(*) FROM dc_model_slots WHERE expires_at>now()) + (SELECT count(*) FROM dc_template_jobs WHERE stage IN ('queued','collecting','indexing') OR refresh_stage IN ('queued','collecting','indexing'))"
    Check-Pg
    if($count -ne '0'){throw 'Catalog work in progress'}
    if(Compare-Object $dbs @(Get-Projects)){throw 'Project list changed'}
    foreach($db in $dbs){
        $count=psql -XAt -v ON_ERROR_STOP=1 -d $db -c "SELECT (SELECT count(*) FROM dc_runs WHERE failure IS NULL AND run_phase IN ('running','draining'))+(SELECT count(*) FROM dataset_builds WHERE dc_native AND status NOT IN ('ready','failed','cancelled'))+(SELECT count(*) FROM dc_routing_authoring WHERE (collection='checks' AND body->>'status' IN ('queued','running')) OR (collection='crawl' AND body->>'status'='running'))"
        Check-Pg
        if($count -ne '0'){throw "Unfinished work in $db"}
    }
}
function Test-Crawler {
    for($i=0;$i -lt 30;$i++){
        $code=curl.exe -s --max-time 2 -o NUL -w '%{http_code}' -X POST http://127.0.0.1:11235/crawl
        if(!$LASTEXITCODE -and $code -eq '401'){return}
        Start-Sleep -Milliseconds 500
    }
    throw 'Crawler health failed'
}
function Start-Stack {
    Start-Service DualContextCrawler
    Test-Crawler
    foreach($id in 'DualContextLedger','DualContextController','DualContextWorker1','DualContextWorker2','DualContextWeb'){Start-Service $id}
    for($i=0;$i -lt 25;$i++){
        $health=curl.exe -sf --max-time 2 -H 'Host: dual.neurondev.net' http://192.168.0.128:47114/health
        if(!$LASTEXITCODE -and $health -match '"ok"'){return}
        Start-Sleep -Milliseconds 400
    }
    throw 'Local health failed'
}
function Test-Public {
    $health=curl.exe -fsS --max-time 10 https://dual.neurondev.net/health
    if($LASTEXITCODE -or $health -notmatch '"ok"'){throw 'HTTPS health failed'}
    if(Get-Service $services|Where-Object Status -ne 'Running'){throw 'Service exited'}
}
if($Mode -eq 'Status'){
    if(Test-Path $state){Get-Content -LiteralPath $state -Encoding UTF8}
    "Active hash: $(Get-Digest $live)"
    Get-Service $services|Format-Table Name,Status
    return
}
if((Get-Digest $binary) -ne $Hash){throw 'Candidate digest mismatch'}
$release=Get-Content -LiteralPath "$stage\release.json" -Raw -Encoding UTF8|ConvertFrom-Json
if($release.commit -ne $Revision -or $release.sha256 -ne $Hash -or
   $release.remote -ne (Get-Digest $PSCommandPath) -or
   $release.crawler -ne (Get-Digest "$stage\crawler.py") -or
   $release.install -ne (Get-Digest "$stage\Install-Services.ps1") -or
   $release.guide -ne (Get-Digest "$stage\README.md")){throw 'Release manifest mismatch'}
& $binary --version
if($LASTEXITCODE){throw 'Candidate start failed'}
if((Get-Service PostgreSQL-17).Status -ne 'Running'){throw 'PostgreSQL unavailable'}
Test-Public
if($Mode -eq 'CheckCandidate'){
    & "$d\runtime\venv\Scripts\python.exe" -B -c "import sys,os,runpy; os.environ['DC_CRAWLER_TOKEN']='candidate'; runpy.run_path(sys.argv[1])" "$stage\crawler.py"
    if($LASTEXITCODE){throw 'Candidate crawler import failed'}
    $socket=[Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback,0)
    $socket.Start()
    $port=$socket.LocalEndpoint.Port
    $socket.Stop()
    $env:DC_RUVENT_TOKEN=[guid]::NewGuid().ToString('N')
    $env:DC_LEDGER_LISTEN="127.0.0.1:$port"
    $candidate=Start-Process -FilePath $binary -ArgumentList ledger -WorkingDirectory $stage -WindowStyle Hidden -PassThru
    try{
        for($i=0;$i -lt 10;$i++){
            if($candidate.HasExited){throw 'Candidate Ruvent exited'}
            if(Get-NetTCPConnection -LocalAddress '127.0.0.1' -LocalPort $port -State Listen -OwningProcess $candidate.Id -ErrorAction SilentlyContinue){
                "Ready $Revision $Hash"
                return
            }
            Start-Sleep -Milliseconds 300
        }
        throw 'Candidate Ruvent unavailable'
    }finally{
        if(!$candidate.HasExited){$candidate.Kill();$candidate.WaitForExit()}
    }
}
if((Get-Digest $live) -eq $Hash -and (Get-Digest "$d\bin\crawler.py") -eq $release.crawler){"Already active $Revision";return}
$lock=[IO.File]::Open("$d\ops\deploy.lock",'OpenOrCreate','ReadWrite','None')
try {
    if((Get-Digest $live) -eq $Hash -and (Get-Digest "$d\bin\crawler.py") -eq $release.crawler){throw 'Already activated by another run'}
    $backup="$d\recovery\$Revision-$([DateTime]::UtcNow.ToString('yyyyMMddHHmmss'))"
    New-Item -ItemType Directory -Path $backup|Out-Null
    Mark-State "Checking $backup"
    $env:Path="$pg\pgsql\bin;"+$env:Path
    $env:PGHOST='127.0.0.1'
    $env:PGPORT='15432'
    $env:PGCLIENTENCODING='UTF8'
    $env:PGUSER='postgres'
    $env:PGPASSWORD=[IO.File]::ReadAllText("$pg\secrets\postgres.pass").Trim()
    $dbs=@(Get-Projects)
    Assert-Idle
    if(Test-Path "$d\ops\release.json"){Copy-Item "$d\ops\release.json" $backup}
    Copy-Item -LiteralPath $live,$config,"$d\bin\crawler.py","$d\README.md","$d\ops\Install-Services.ps1" -Destination $backup
    foreach($db in @('dualcontext_control')+$dbs){
        pg_dump -Fc -d $db -f "$backup\$db.dump"
        Check-Pg
        pg_restore -l "$backup\$db.dump"|Out-Null
        Check-Pg
    }
    Assert-Idle
    Mark-State 'Stopping'
    $swapped=$false
    try{
        Stop-Service DualContextWeb
        Assert-Idle
        foreach($id in $services[1..4]){Stop-Service $id}
        Assert-Idle
        $env:PGPASSWORD=$null
        if(Test-Path "$d\data\journal"){Copy-Item "$d\data\journal" "$backup\journal" -Recurse}
        $xml=[xml][IO.File]::ReadAllText($config)
        if($xml.service.id -ne 'DualContextLedger'){throw 'Unexpected service config'}
        $old=$xml.SelectSingleNode('/service/env[@name="DC_LEDGER_DIR"]')
        Stop-Service DualContextCrawler
        $swapped=$true
        Copy-Item "$stage\crawler.py" "$d\bin\crawler.py" -Force
        if((Get-Digest "$d\bin\crawler.py") -ne $release.crawler){throw 'Crawler digest mismatch'}
        if($old){$null=$old.ParentNode.RemoveChild($old);$xml.Save($config)}
        Copy-Item $binary $live -Force
        if((Get-Digest $live) -ne $Hash){throw 'Activation digest mismatch'}
        Start-Stack
        Test-Public
        Mark-State 'PublicReady'
        Copy-Item "$stage\Install-Services.ps1" "$d\ops\Install-Services.ps1" -Force
        Copy-Item "$stage\README.md" "$d\README.md" -Force
        Copy-Item "$stage\release.json" "$d\ops\release.json" -Force
        Mark-State 'Committed'
    }catch{
        if($swapped){
            foreach($id in $services){Stop-Service $id}
            Stop-Service DualContextCrawler
            Copy-Item "$backup\crawler.py" "$d\bin\crawler.py" -Force
            if(Test-Path "$backup\release.json"){Copy-Item "$backup\release.json" "$d\ops\release.json" -Force}
            Copy-Item "$backup\dualcontextrust.exe" $live -Force
            Copy-Item "$backup\DualContextLedger.xml" $config -Force
            Copy-Item "$backup\README.md" "$d\README.md" -Force
            Copy-Item "$backup\Install-Services.ps1" "$d\ops\Install-Services.ps1" -Force
        }
        Start-Stack
        Test-Public
        Mark-State 'Restored'
        throw
    }
}finally{
    $env:PGPASSWORD=$null
    $lock.Dispose()
}
