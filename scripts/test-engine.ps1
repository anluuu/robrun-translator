param([switch]$Gpu, [switch]$Amd)
# Runs the engine tests and ends with one line totalling every test binary (task-done records the last line).
# -Amd builds and tests the AMD flavor (Vulkan + DirectML); -Gpu also runs the ignored GPU tests.
. .\scripts\rust-env.ps1 -Amd:$Amd
$flags = @($env:RRT_CARGO_FLAGS -split ' ' | Where-Object { $_ })
$lines = @(cargo test -p rrt-engine @flags 2>&1 | ForEach-Object { "$_" })
$code = $LASTEXITCODE
if ($Gpu -and $code -eq 0) {
    $lines += @(cargo test -p rrt-engine @flags -- --ignored --test-threads=1 2>&1 | ForEach-Object { "$_" })
    $code = $LASTEXITCODE
}
$results = $lines | Where-Object { $_ -match 'test result|FAILED|^error' }
$results
$passed = 0; $failed = 0
foreach ($r in $results) {
    if ($r -match '(\d+) passed; (\d+) failed') { $passed += [int]$Matches[1]; $failed += [int]$Matches[2] }
}
"TOTAL: $passed passed, $failed failed (exit $code)"
exit $code
