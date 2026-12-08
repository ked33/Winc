param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [Parameter(Mandatory = $true)][string]$ReportDirectory,
    [string]$SourceRunId
)

$ErrorActionPreference = 'Stop'
$exe = (Resolve-Path -LiteralPath $Executable).Path
$buildInfoPath = Join-Path (Split-Path -Parent $exe) 'build-info.json'
$buildInfo = if (Test-Path -LiteralPath $buildInfoPath) {
    Get-Content -LiteralPath $buildInfoPath -Raw | ConvertFrom-Json
} else { $null }
$report = [IO.Path]::GetFullPath($ReportDirectory)
[IO.Directory]::CreateDirectory($report) | Out-Null
$samples = Join-Path $report 'samples'
[IO.Directory]::CreateDirectory($samples) | Out-Null
$utf8 = [Text.UTF8Encoding]::new($false)

# Samples stay in this report directory; benchmark mode skips session state.
# The executable reads its untouched portable data directory for configuration.
$source = Join-Path $samples 'source.rs'
$large = Join-Path $samples 'large.txt'
$markdown = Join-Path $samples 'preview.md'
$photo = Join-Path $samples 'photo.jpg'
[IO.File]::WriteAllText($source, ('fn main() { println!("benchmark"); }' + "`n") * 30000, $utf8)
[IO.File]::WriteAllText($large, ('0123456789 abcdefghij ' * 8 + "`n") * 200000, $utf8)
[IO.File]::WriteAllText($markdown, ("# Heading`n`nA paragraph with **bold** and a [link](https://example.com).`n`n" * 2000), $utf8)
Add-Type -AssemblyName System.Drawing
$bitmap = [Drawing.Bitmap]::new(6000, 4000)
$graphics = [Drawing.Graphics]::FromImage($bitmap)
try {
    $graphics.Clear([Drawing.Color]::CornflowerBlue)
    $graphics.FillEllipse([Drawing.Brushes]::Orange, 300, 400, 4500, 2500)
    $bitmap.Save($photo, [Drawing.Imaging.ImageFormat]::Jpeg)
} finally {
    $graphics.Dispose()
    $bitmap.Dispose()
}

function Start-BenchmarkProcess([string]$File, [string]$Mode) {
    $start = [Diagnostics.ProcessStartInfo]::new($exe)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.ArgumentList.Add('--new-instance')
    $start.ArgumentList.Add($File)
    $start.Environment['WINC_BENCH'] = $Mode
    $process = [Diagnostics.Process]::Start($start)
    return @{
        Process = $process
        Output = $process.StandardOutput.ReadToEndAsync()
        Error = $process.StandardError.ReadToEndAsync()
    }
}

function Stop-BenchmarkProcess($Run) {
    try {
        if (-not $Run.Process.HasExited) { $Run.Process.Kill($true) }
        if (-not $Run.Process.WaitForExit(10000)) { throw 'benchmark process did not exit' }
    } finally {
        $Run.Process.Dispose()
    }
}

function Read-BenchmarkFields([string]$Output) {
    $fields = @{}
    foreach ($match in [regex]::Matches($Output, '(?m)([a-z][a-z0-9_]*)=([0-9]+(?:\.[0-9]+)?)')) {
        $fields[$match.Groups[1].Value] = [double]::Parse($match.Groups[2].Value, [Globalization.CultureInfo]::InvariantCulture)
    }
    return $fields
}

function Measure-Frames([string]$File, [string]$Mode) {
    $started = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $run = Start-BenchmarkProcess $File $Mode
    try {
        if (-not $run.Process.WaitForExit(120000)) { throw "$Mode benchmark timed out" }
        $output = $run.Output.GetAwaiter().GetResult()
        $errorText = $run.Error.GetAwaiter().GetResult()
        if ($run.Process.ExitCode -ne 0) { throw "$Mode benchmark failed: $errorText" }
        $fields = Read-BenchmarkFields $output
        $required = if ($Mode -eq 'startup') { 'first_present_epoch_ms' } else { 'p95_ms' }
        if (-not $fields.ContainsKey($required)) { throw "$Mode benchmark did not report $required" }
        if ($Mode -eq 'startup') { $fields['first_frame_ms'] = $fields[$required] - $started }
        return @{ sample = [IO.Path]::GetFileName($File); mode = $Mode; metrics = $fields }
    } finally {
        Stop-BenchmarkProcess $run
    }
}

function Measure-Memory([string]$File) {
    $run = Start-BenchmarkProcess $File 'idle'
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $peakPrivate = 0L
    $peakWorking = 0L
    try {
        # Sample private bytes as well as resident pages; their meanings differ.
        do {
            Start-Sleep -Milliseconds 100
            $run.Process.Refresh()
            if ($run.Process.HasExited) { throw 'memory benchmark exited before sampling finished' }
            $peakPrivate = [Math]::Max($peakPrivate, $run.Process.PrivateMemorySize64)
            $peakWorking = [Math]::Max($peakWorking, $run.Process.PeakWorkingSet64)
        } while ($timer.Elapsed.TotalSeconds -lt 5)
        $metrics = @{
            private_bytes = $run.Process.PrivateMemorySize64
            sampled_peak_private_bytes = $peakPrivate
            working_set_bytes = $run.Process.WorkingSet64
            peak_working_set_bytes = $peakWorking
            cpu_ms = $run.Process.TotalProcessorTime.TotalMilliseconds
            sample_duration_ms = $timer.Elapsed.TotalMilliseconds
            sample_interval_ms = 100
        }
        return @{ sample = [IO.Path]::GetFileName($File); mode = 'memory'; metrics = $metrics }
    } finally {
        Stop-BenchmarkProcess $run
    }
}

$results = [Collections.Generic.List[object]]::new()
try {
    foreach ($file in @($source, $large, $markdown, $photo)) {
        for ($trial = 1; $trial -le 3; $trial++) {
            $result = Measure-Frames $file 'startup'
            $result['trial'] = $trial
            $results.Add($result)
        }
        $results.Add((Measure-Memory $file))
    }
    $results.Add((Measure-Frames $source 'scroll'))
    $results.Add((Measure-Frames $markdown 'preview'))
} finally {
    @{
        schema = 1
        commit = $buildInfo.commit
        benchmark_commit = $env:GITHUB_SHA
        source_run_id = $SourceRunId
        run_number = $env:GITHUB_RUN_NUMBER
        os = [Environment]::OSVersion.VersionString
        processors = [Environment]::ProcessorCount
        results = $results.ToArray()
        notes = @(
            'Hosted runner measurements are a baseline, not a hardware-independent performance gate.'
            'Startup trials share OS caches; these are not controlled cold-start measurements.'
            'First-frame time does not imply that image decoding or Markdown layout is complete.'
            'Memory is sampled during the first five seconds; final values are not guaranteed steady state.'
            'Private-byte peaks are sampled every 100 ms and can miss shorter allocations.'
            'The 24-megapixel JPEG is generated locally without network access.'
        )
    } | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $report 'benchmark.json') -Encoding utf8NoBOM
}
$results | ForEach-Object {
    "{0}: {1} {2}" -f $_.sample, $_.mode, ($_.metrics | ConvertTo-Json -Compress)
}
