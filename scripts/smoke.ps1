param(
    [string]$BaseUrl = 'http://127.0.0.1:18083',
    [string]$EnvironmentFile,
    [string]$ProjectName,
    [ValidatePattern('^[a-z0-9_]{1,32}$')][string]$Project = 'default',
    [ValidatePattern('^[a-z0-9_]{1,32}$')][string]$OtherProject,
    [switch]$Restart
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Add-Type -AssemblyName System.Net.Http
$workspace = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$compose = @('compose', '--project-directory', $workspace, '-f', (Join-Path $workspace 'compose.yml'))
if ($EnvironmentFile) { $compose += @('--env-file', (Resolve-Path -LiteralPath $EnvironmentFile).Path) }
if ($ProjectName) { $compose += @('--project-name', $ProjectName) }
$origin = $BaseUrl.TrimEnd('/')
$target = [Uri]$origin
if ($target.Scheme -ne 'https' -and -not ($target.Scheme -eq 'http' -and $target.IsLoopback)) {
    throw 'Use HTTPS or loopback HTTP for authenticated smoke tests'
}
$handler = [Net.Http.HttpClientHandler]::new()
$handler.AllowAutoRedirect = $false
$client = [Net.Http.HttpClient]::new($handler)
$client.Timeout = [TimeSpan]::FromSeconds(52)
$api = "$origin/api/projects"
$utf8 = [Text.UTF8Encoding]::new($false, $true)
$query = @{ query = 'What is the current production file upload limit?'; effort = 'light'; size = 'small' }

function Assert-Check($Condition, [string]$Message) {
    if (-not $Condition) { throw $Message }
}

function Await-Response($Task, [int]$Status = 200) {
    $response = $Task.GetAwaiter().GetResult()
    try {
        $body = $response.Content.ReadAsStringAsync().GetAwaiter().GetResult()
        Assert-Check ([int]$response.StatusCode -eq $Status) "HTTP status $([int]$response.StatusCode), expected $Status. $body"
        if ($body) { return ConvertFrom-Json $body }
    } finally {
        $response.Dispose()
    }
}

function New-JsonContent($Object) {
    return [Net.Http.StringContent]::new((ConvertTo-Json -InputObject $Object -Depth 20 -Compress), $utf8, 'application/json')
}

function Post-Json([string]$Url, $Object, [int]$Status = 200) {
    $content = New-JsonContent $Object
    try { return Await-Response ($client.PostAsync($Url, $content)) $Status }
    finally { $content.Dispose() }
}

function New-Fixture([string]$Version, [string]$Limit, [string]$OlderLimit) {
    $prefix = [char]0xD55C
    return @(
        @{ id = 'dc_rust_smoke_release'; revision = 'r1'; title = 'Upload reference'; origin = 'urn:smoke:release'
            text = "$prefix`nThe active release is $Version." },
        @{ id = 'dc_rust_smoke_limits'; revision = 'r1'; title = 'Upload reference'; origin = 'urn:smoke:limits'
            text = "| Version | Upload capacity |`n| --- | --- |`n| v2 | $OlderLimit |`n| $Version | $Limit |" }
    )
}

function Assert-Answer($Answer, $Docs, [string]$Version, [string]$Limit, [string]$Excluded) {
    Assert-Check ($Answer.coverage -eq 'ok' -and @($Answer.missing).Count -eq 0) 'Expected complete cited context'
    Assert-Check ($Answer.context.Contains($Limit) -and -not $Answer.context.Contains($Excluded)) 'Incorrect deployment limit'
    $citations = @($Answer.citations)
    $release = @($citations | Where-Object { $_.document_id -eq $Docs[0].id -and $_.text -like "*$Version*" })
    $row = @($citations | Where-Object { $_.document_id -eq $Docs[1].id -and $_.text -like "*$Limit*" })
    Assert-Check ($release.Count -eq 1 -and $row.Count -eq 1) 'Expected the deployment statement and the exact version-specific row'
    foreach ($citation in $citations) {
        $document = @($Docs | Where-Object { $_.id -eq $citation.document_id -and $_.revision -eq $citation.revision })
        Assert-Check ($document.Count -eq 1 -and $document[0].origin -eq $citation.origin) 'Unexpected citation source'
        $bytes = $utf8.GetBytes($document[0].text)
        $start = [int]$citation.start_byte
        $end = [int]$citation.end_byte
        Assert-Check (0 -le $start -and $start -lt $end -and $end -le $bytes.Length) 'Invalid citation offsets'
        Assert-Check ($utf8.GetString($bytes, $start, $end - $start) -ceq $citation.text) 'Citation differs from original UTF-8 bytes'
    }
}

function New-Rpc($Id, [string]$Method, $Params) {
    return @{ jsonrpc = '2.0'; id = $Id; method = $Method; params = $Params }
}

function Invoke-Stdio($Initialize, $Call) {
    $start = [Diagnostics.ProcessStartInfo]::new()
    $start.FileName = (Get-Command docker -CommandType Application | Select-Object -First 1).Source
    $start.WorkingDirectory = $workspace
    $command = $compose + @('exec', '-T', '--user', '65532:65532', 'app', '/usr/local/bin/dualcontextrust', '--stdio', $Project)
    $start.Arguments = ($command | ForEach-Object { '"' + $_ + '"' }) -join ' '
    $start.UseShellExecute = $false
    $start.RedirectStandardInput = $true
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = $utf8
    $process = [Diagnostics.Process]::Start($start)
    $stderr = $process.StandardError.ReadToEndAsync()
    try {
        foreach ($request in @($Initialize, $Call)) {
            $process.StandardInput.WriteLine((ConvertTo-Json -InputObject $request -Depth 20 -Compress))
            $process.StandardInput.Flush()
            $read = $process.StandardOutput.ReadLineAsync()
            Assert-Check ($read.Wait(49000)) 'MCP stdio response timed out'
            $line = $read.GetAwaiter().GetResult()
            Assert-Check (-not [string]::IsNullOrEmpty($line)) 'MCP stdio closed without a response'
            $rpc = ConvertFrom-Json $line
            Assert-Check ($rpc.jsonrpc -eq '2.0' -and $rpc.id -eq $request.id -and $null -eq $rpc.error) 'MCP stdio returned an invalid RPC result'
            $rpc.result
        }
        $process.StandardInput.Close()
        Assert-Check ($process.WaitForExit(5000) -and $process.ExitCode -eq 0) 'MCP stdio did not exit successfully'
    } catch {
        if ($stderr.IsCompleted) { Write-Warning ($stderr.GetAwaiter().GetResult()) }
        throw
    } finally {
        if (-not $process.HasExited) { $process.Kill() }
        $process.Dispose()
    }
}

function Invoke-ComposeChecked {
    $result = & docker @compose @args
    if ($LASTEXITCODE -ne 0) { throw 'Docker Compose command failed' }
    return $result
}

function Test-DatabaseRoles {
    $ownRole = "dc_rust_$Project"
    $otherRole = "dc_rust_$OtherProject"
    $sql = "SELECT has_database_privilege('$ownRole', '$ownRole', 'CONNECT') AND has_database_privilege('$otherRole', '$otherRole', 'CONNECT') AND NOT has_database_privilege('$ownRole', '$otherRole', 'CONNECT') AND NOT has_database_privilege('$otherRole', '$ownRole', 'CONNECT');"
    $allowed = Invoke-ComposeChecked exec -T --user postgres app psql -w -X -U postgres -d postgres -At -v ON_ERROR_STOP=1 -c $sql
    Assert-Check (($allowed -join '').Trim() -eq 't') 'PostgreSQL project roles must have CONNECT only on their own project database'
    Write-Output 'postgres role isolation ok'
}

function Set-WorkerSignal([string]$Signal) {
    $script = @'
set -e
workers=()
for file in /proc/[0-9]*/cmdline; do
    argv=()
    mapfile -d '' -t argv 2>/dev/null < "$file" || continue
    if [[ "${argv[0]:-}" == dualcontextrust && "${argv[1]:-}" == worker ]]; then
        pid=${file%/cmdline}
        workers+=("${pid##*/}")
    fi
done
(( ${#workers[@]} > 0 ))
kill "-$1" "${workers[@]}"
'@
    $script | & docker @compose exec -T app bash -c "tr -d '\r' | bash -s -- $Signal"
    if ($LASTEXITCODE -ne 0) { throw "Could not send $Signal to the workers" }
}

function Get-RunValue([string]$Sql) {
    $row = Invoke-ComposeChecked exec -T --user postgres app psql -w -X -U postgres -d "dc_rust_$Project" -At -v ON_ERROR_STOP=1 -c $Sql
    return ($row -join '').Trim()
}

function Test-Restart($Docs) {
    # Freeze workers until the outbox confirms Ruvent accepted the request in memory.
    $marker = [Guid]::NewGuid().ToString('D')
    $request = [Net.Http.HttpRequestMessage]::new([Net.Http.HttpMethod]::Post, "$api/$Project/augment")
    $request.Headers.Add('X-DualContext-Invocation', $marker)
    $request.Content = New-JsonContent $query
    $workersPaused = $false
    try {
        Set-WorkerSignal STOP
        $workersPaused = $true
        $pendingResponse = $client.SendAsync($request)
        $sql = "SELECT i.run_id FROM dc_run_invocations i WHERE i.key='$marker' AND EXISTS (SELECT 1 FROM dc_entry_outbox o WHERE o.run_id=i.run_id AND o.published_at IS NOT NULL);"
        $deadline = [DateTime]::UtcNow.AddSeconds(7)
        do {
            $runId = Get-RunValue $sql
            if (-not $runId) { Start-Sleep -Milliseconds 150 }
        } until ($runId -or $pendingResponse.IsCompleted -or [DateTime]::UtcNow -ge $deadline)
        Assert-Check ($runId -match '^[a-f0-9-]{36}$' -and -not $pendingResponse.IsCompleted) 'Ingress did not reach the ledger with workers paused'

        Invoke-ComposeChecked restart --timeout 0 app | Out-Null
        $workersPaused = $false
        Invoke-ComposeChecked up -d --no-build --wait --wait-timeout 150 app | Out-Null

        # The old HTTP connection drops. Check the stored result for that same run.
        $sql = "SELECT snapshot #> '{termination,result}' FROM dc_runs WHERE id='$runId' AND failure IS NULL;"
        $deadline = [DateTime]::UtcNow.AddSeconds(40)
        do {
            $result = Get-RunValue $sql
            if (-not $result -or $result -eq 'null') { Start-Sleep -Milliseconds 150 }
        } until (($result -and $result -ne 'null') -or [DateTime]::UtcNow -ge $deadline)
        Assert-Check ($result -and $result -ne 'null') 'The queued run did not complete after the container restarted'
        $answer = ConvertFrom-Json $result
        Assert-Answer $answer $Docs 'v3' '64 MiB' '32 MiB'
        Write-Output 'restart ok (the same queued run completed after a full container restart)'
    } finally {
        $request.Dispose()
        if ($workersPaused) { Set-WorkerSignal CONT }
    }
}

try {
    if (-not $env:DC_HTTP_API_KEY) { throw 'Set DC_HTTP_API_KEY for this deployment' }
    $client.DefaultRequestHeaders.Authorization = [Net.Http.Headers.AuthenticationHeaderValue]::new('Bearer', $env:DC_HTTP_API_KEY)
    Assert-Check ($OtherProject -ne $Project) 'Select a separate project for the isolation check'
    $health = Await-Response ($client.GetAsync("$origin/health"))
    Assert-Check ($health.status -eq 'ok') 'Health check failed'
    $entryResponse = $client.GetAsync("$origin/").GetAwaiter().GetResult()
    try {
        Assert-Check ($entryResponse.IsSuccessStatusCode -and $entryResponse.Content.Headers.ContentType.MediaType -eq 'text/html') 'Browser entry page did not return HTML'
    } finally { $entryResponse.Dispose() }
    $projects = @(Await-Response ($client.GetAsync($api)))
    Assert-Check ($projects -contains $Project) 'Browser project list is missing the active project'
    Write-Output 'browser entry and project list ok'

    $docs = New-Fixture 'v3' '64 MiB' '32 MiB'
    foreach ($doc in $docs) { Post-Json "$api/$Project/documents" $doc 204 }
    $answer = Post-Json "$api/$Project/augment" $query
    Assert-Answer $answer $docs 'v3' '64 MiB' '32 MiB'
    Write-Output 'http ok (two original sources and exact byte offsets)'

    if ($OtherProject) {
        $foreignDocs = New-Fixture 'v9' '128 MiB' '256 MiB'
        foreach ($doc in $foreignDocs) { Post-Json "$api/$OtherProject/documents" $doc 204 }
        Assert-Answer (Post-Json "$api/$OtherProject/augment" $query) $foreignDocs 'v9' '128 MiB' '64 MiB'
        Assert-Answer (Post-Json "$api/$Project/augment" $query) $docs 'v3' '64 MiB' '128 MiB'
        Write-Output 'project isolation ok (same document IDs, different results)'
        Test-DatabaseRoles
    }

    $initialize = New-Rpc 1 'initialize' @{ protocolVersion = '2025-11-25'; capabilities = @{}; clientInfo = @{ name = 'smoke'; version = '1' } }
    $call = New-Rpc 2 'tools/call' @{ name = 'augment_context'; arguments = $query }
    $mcp = Post-Json "$api/$Project/mcp" $call
    Assert-Check ($mcp.id -eq $call.id -and -not $mcp.result.isError -and $mcp.result.content[0].text.Contains($answer.context)) 'HTTP MCP context differs'
    $stdio = @(Invoke-Stdio $initialize $call)
    Assert-Check ($stdio.Count -eq 2 -and $stdio[0].protocolVersion -eq $initialize.params.protocolVersion) 'MCP stdio initialization failed'
    Assert-Check (-not $stdio[1].isError -and $stdio[1].content[0].text.Contains($answer.context)) 'MCP stdio context differs'
    Write-Output 'mcp ok (HTTP and stdio)'

    if ($Restart) { Test-Restart $docs }
} finally {
    $client.Dispose()
}
