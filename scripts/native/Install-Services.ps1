param([string]$Root = 'C:\Users\Public\Desktop\DualContext',
    [string]$Postgres = 'C:\Services\PostgreSQL\17',
    [string]$Wrapper = 'C:\Users\Public\Desktop\P4Studio\Server\P4Studio.exe',
    [string[]]$Only = @('Ledger','Controller','Crawler','Worker1','Worker2','Web'))
$ErrorActionPreference='Stop'
$d=(Resolve-Path -LiteralPath $Root).Path
$cfg=Get-Content -Encoding UTF8 -Raw "$d\secrets\native.json" | ConvertFrom-Json
$python="$d\runtime\venv\Scripts\python.exe"
$path="$d\runtime\pgclient;$d\runtime\git\cmd;$d\runtime\git\mingw64\bin;$d\runtime\venv\Scripts;$env:SystemRoot\System32;$env:SystemRoot"
function Grant-ServiceAccess($target,$rights) {
    & icacls.exe $target /grant:r ("NT SERVICE\"+$id+":"+$rights) | Out-Null
    if($LASTEXITCODE){throw "ACL failed on $target"}
}
function Escape-Xml($val){[Security.SecurityElement]::Escape([string]$val)}
$commands=[ordered]@{Ledger='ledger'; Controller='project-control'; Crawler="-B $d\bin\crawler.py"; Worker1='worker'; Worker2='worker'; Web='serve'}
foreach($role in $commands.Keys){
    if($role -notin $Only){continue}
    $id="DualContext$role"
    $homeDir="$d\temp\$id"
    $svcDir="$d\services\$id"
    $log="$d\logs\$id"
    $exe="$svcDir\$id.exe"
    $xml="$svcDir\$id.xml"
    $command=$commands[$role]
    $app=if($role -eq 'Crawler'){$python}else{"$d\bin\dualcontextrust.exe"}
    $vars=@{PATH=$path; PYTHONUTF8='1'; PYTHONDONTWRITEBYTECODE='1'; TEMP=$homeDir; TMP=$homeDir; HOME=$homeDir; USERPROFILE=$homeDir; LOCALAPPDATA=$homeDir; APPDATA=$homeDir}
    $depends=@()
    if($role -eq 'Crawler'){
        $vars.PLAYWRIGHT_BROWSERS_PATH="$d\runtime\browsers"
        $vars.CRAWL4_AI_BASE_DIRECTORY=$homeDir
        $vars.CRAWL4AI_NO_CLOUD_NOTICE='1'
        $vars.DC_CRAWLER_TOKEN=$cfg.DC_CRAWLER_TOKEN
    }elseif($role -eq 'Ledger'){
        $vars.DC_LEDGER_LISTEN=$cfg.DC_LEDGER_LISTEN
        $vars.DC_RUVENT_TOKEN=$cfg.DC_RUVENT_TOKEN
    }else{
        $depends+='PostgreSQL-17'
        foreach($item in $cfg.PSObject.Properties){
            if($item.Name -notmatch '^DC_[A-Z0-9_]+$' -or $item.Name -eq 'DC_PG_ADMIN_PASSWORD'){throw 'Invalid configuration'}
            if($role -eq 'Controller' -and $item.Name -notmatch '^DC_(PROJECTS|LEGACY_PROJECTS|PROJECT_KEY|PG_HOST|PG_PORT|CATALOG_DATABASE)$'){continue}
            if($item.Value -ne ''){$vars[$item.Name]=$item.Value}
        }
        if($role -eq 'Controller'){
            $vars.DC_PG_ADMIN_PASSWORD=[IO.File]::ReadAllText("$Postgres\secrets\postgres.pass").Trim()
        }else{
            $depends+='DualContextLedger'
            $vars.DC_PYTHON=$python
            $vars.DC_LEGACY_MODEL_LOOPBACK='true'
            $vars.DC_WEB_ROOT="$d\ui"
            $vars.DC_TEMPLATE_WORKER="$d\commonsense\recipe\worker.py"
            $vars.DC_TEMPLATE_PATH=$path
        }
    }
    if(Get-Service $id -ErrorAction SilentlyContinue){throw "$id is already installed"}
    foreach($folder in $homeDir,$svcDir,$log){New-Item -ItemType Directory -Force -Path $folder | Out-Null}
    Copy-Item -LiteralPath $Wrapper -Destination $exe
    $body="<service><id>$id</id><name>DualContext $role</name><description>DualContext $role</description><executable>$(Escape-Xml $app)</executable><arguments>$(Escape-Xml $command)</arguments><workingdirectory>$(Escape-Xml $homeDir)</workingdirectory><startmode>Automatic</startmode><stoptimeout>30 sec</stoptimeout><logpath>$(Escape-Xml $log)</logpath>"
    foreach($dep in $depends){$body+="<depend>$dep</depend>"}
    foreach($key in $vars.Keys){$body+='<env name="'+$key+'" value="'+(Escape-Xml $vars[$key])+'"/>'}
    $body+='<onfailure action="restart" delay="5 sec"/><onfailure action="restart" delay="15 sec"/><onfailure action="restart" delay="30 sec"/><log mode="roll-by-size"><sizeThreshold>4096</sizeThreshold><keepFiles>4</keepFiles></log></service>'
    [IO.File]::WriteAllText($xml,$body,[Text.UTF8Encoding]::new($false))
    & $exe install | Out-Null
    if($LASTEXITCODE){throw "$id install failed"}
    & sc.exe config $id obj= "NT SERVICE\$id" | Out-Null
    if($LASTEXITCODE){throw "$id account failed"}
    Grant-ServiceAccess $d '(RX)'
    Grant-ServiceAccess $svcDir '(OI)(CI)(RX)'
    Grant-ServiceAccess "$d\bin" '(OI)(CI)(RX)'
    Grant-ServiceAccess $homeDir '(OI)(CI)(M)'
    Grant-ServiceAccess $log '(OI)(CI)(M)'
    if($role -notin 'Ledger','Controller'){Grant-ServiceAccess "$d\runtime" '(OI)(CI)(RX)'}
    if($role -in 'Worker1','Worker2','Web' -and $cfg.DC_SOURCE_ROOT -eq "$d\source-cache"){
        Grant-ServiceAccess "$d\source-cache" '(OI)(CI)(RX)'
    }
    if($role -eq 'Web'){
        Grant-ServiceAccess "$d\ui" '(OI)(CI)(RX)'
        Grant-ServiceAccess "$d\commonsense" '(OI)(CI)(RX)'
    }
    "$id installed"
}
