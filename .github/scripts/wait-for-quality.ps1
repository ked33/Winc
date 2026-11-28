# The release build runs in parallel with checks, but only a checked commit may be uploaded.
$ErrorActionPreference = 'Stop'
foreach ($name in @('GITHUB_REPOSITORY', 'GITHUB_RUN_ID', 'GITHUB_RUN_ATTEMPT')) {
    if (-not [Environment]::GetEnvironmentVariable($name)) { throw "missing $name" }
}
$runPath = "repos/$env:GITHUB_REPOSITORY/actions/runs/$env:GITHUB_RUN_ID"
$response = & gh api $runPath
if ($LASTEXITCODE -ne 0) { throw 'cannot verify the workflow run' }
$run = ($response -join "`n") | ConvertFrom-Json
if ($run.id -ne [long]$env:GITHUB_RUN_ID -or -not $run.head_sha) { throw 'unexpected workflow run' }
# PR jobs report the source head SHA, while GITHUB_SHA may be the synthetic merge commit.
$expectedHead = $run.head_sha
$endpoint = "$runPath/attempts/$env:GITHUB_RUN_ATTEMPT/jobs?per_page=100"
$deadline = [DateTime]::UtcNow.AddMinutes(60)
$lastStatus = ''
while ([DateTime]::UtcNow -lt $deadline) {
    $response = & gh api --paginate --slurp $endpoint
    if ($LASTEXITCODE -ne 0) { throw 'cannot verify the quality check result' }
    $pages = ($response -join "`n") | ConvertFrom-Json
    # Only this attempt counts. Re-run all jobs so a previous success cannot bypass new checks.
    $checks = @($pages | ForEach-Object { $_.jobs } |
        Where-Object { $_.name -ceq 'Windows quality checks' })
    if ($checks.Count -gt 1) { throw 'ambiguous quality check jobs' }
    if ($checks.Count -gt 0) {
        $check = $checks[0]
        if ($check.head_sha -cne $expectedHead) { throw 'quality checks belong to another commit' }
        if ($check.run_attempt -ne [int]$env:GITHUB_RUN_ATTEMPT) { throw 'quality checks belong to another attempt; re-run all jobs' }
        if ($check.status -eq 'completed') {
            if ($check.conclusion -ne 'success') {
                throw "quality checks ended with $($check.conclusion); artifact upload is blocked"
            }
            Write-Output "Quality checks passed for $($check.head_sha) (attempt $($check.run_attempt))."
            exit 0
        }
        $status = "Waiting for quality checks: $($check.status) (attempt $($check.run_attempt))."
    } else {
        if ([int]$env:GITHUB_RUN_ATTEMPT -gt 1) {
            throw 'this attempt has no quality check job; use Re-run all jobs'
        }
        $status = 'Waiting for the quality check job to appear.'
    }
    if ($status -ne $lastStatus) { Write-Output $status; $lastStatus = $status }
    Start-Sleep -Seconds 15
}
throw 'timed out waiting for quality checks; artifact upload is blocked; re-run all jobs'
