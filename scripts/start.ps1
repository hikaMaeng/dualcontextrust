param(
    [ValidateRange(1, 32)][int]$Workers = 2,
    [string]$EnvironmentFile,
    [ValidatePattern('^[a-z0-9][a-z0-9_-]*$')][string]$ProjectName
)
$ErrorActionPreference = 'Stop'
$project = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$envFile = if ($EnvironmentFile) { [IO.Path]::GetFullPath($EnvironmentFile) } else { Join-Path $project '.env' }
if (-not (Test-Path -LiteralPath $envFile)) {
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    try {
        $settings = foreach ($key in @('DC_PROJECT_KEY', 'DC_RUVENT_TOKEN', 'DC_PG_ADMIN_PASSWORD', 'DC_HTTP_API_KEY')) {
            $bytes = New-Object byte[] 32
            $rng.GetBytes($bytes)
            $key + '=' + ([BitConverter]::ToString($bytes)).Replace('-', '').ToLowerInvariant()
        }
        [IO.File]::WriteAllLines($envFile, [string[]]$settings, [Text.UTF8Encoding]::new($false))
    } finally { $rng.Dispose() }
}
$compose = @('compose', '--project-directory', $project, '--env-file', $envFile, '-f', (Join-Path $project 'compose.yml'))
if ($ProjectName) { $compose += @('--project-name', $ProjectName) }

function Invoke-Docker {
    & docker @args
    if ($LASTEXITCODE -ne 0) { throw "Docker failed with exit code $LASTEXITCODE" }
}

$settings = Invoke-Docker @compose --profile '*' config --format json | ConvertFrom-Json
$services = @($settings.services.PSObject.Properties.Name)
if ($services.Count -ne 1 -or $services[0] -cne 'app') {
    throw 'Compose must define exactly one service named app, including all profiles'
}
foreach ($replicas in @($settings.services.app.scale, $settings.services.app.deploy.replicas)) {
    if ($null -ne $replicas -and $replicas -ne 1) { throw 'The app service must have exactly one replica' }
}

$temp = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
$staging = Join-Path $temp ('dualcontextrust-' + [Guid]::NewGuid())
$artifact = Join-Path $staging 'artifact'
$previousArtifact = $env:DC_ARTIFACT_DIR
$previousWorkers = $env:DC_WORKERS
try {
    $env:DC_ARTIFACT_DIR = $artifact
    $env:DC_WORKERS = [string]$Workers
    Invoke-Docker buildx build --file (Join-Path $project 'docker/build.Dockerfile') `
        --output "type=local,dest=$artifact" $project
    $ruventRevision = [IO.File]::ReadAllText((Join-Path $artifact 'ruvent-revision')).Trim()
    if ($ruventRevision -cnotmatch '\A[0-9a-f]{40}\z') { throw 'Build artifact has an invalid Ruvent Git revision' }
    Invoke-Docker @compose build --build-arg "RUVENT_GIT_REVISION=$ruventRevision" app

    $legacyFilters = @('--filter', "label=com.docker.compose.project=$($settings.name)", '--filter', 'label=com.docker.compose.oneoff=False')
    $legacy = @()
    $running = @()
    foreach ($service in @('worker', 'provision', 'ledger', 'postgres')) {
        $filter = "label=com.docker.compose.service=$service"
        $legacy += @(Invoke-Docker ps -aq @legacyFilters --filter $filter)
        $running += @(Invoke-Docker ps -q @legacyFilters --filter $filter)
    }
    if ($running.Count) {
        # Release the old PostgreSQL and Ruvent volume mounts before starting their replacements.
        Invoke-Docker @compose stop app
        Invoke-Docker stop @running
    }
    Invoke-Docker @compose up -d --no-build --wait --wait-timeout 150
    if ($legacy.Count) { Invoke-Docker rm @legacy }
    $projectFilter = "label=com.docker.compose.project=$($settings.name)"
    $containers = @(Invoke-Docker ps -aq --filter $projectFilter --filter 'label=com.docker.compose.project.config_files')
    $running = @(Invoke-Docker ps -q --filter $projectFilter)
    if ($containers.Count -ne 1 -or $running.Count -ne 1 -or $containers[0] -ne $running[0]) {
        throw "Expected one running app container and no other Compose containers in $($settings.name)"
    }
} finally {
    $env:DC_ARTIFACT_DIR = $previousArtifact
    $env:DC_WORKERS = $previousWorkers
    if (Test-Path -LiteralPath $staging) {
        $resolved = (Resolve-Path -LiteralPath $staging -ErrorAction Stop).Path
        if ($resolved -ne $staging -or [IO.Directory]::GetParent($resolved).FullName -ne $temp.TrimEnd('\', '/')) {
            throw "Unexpected build directory $resolved"
        }
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
