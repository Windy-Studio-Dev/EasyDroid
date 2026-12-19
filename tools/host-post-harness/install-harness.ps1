# Install the host post harness into an existing gfxstream checkout.
# Idempotent: copies the .cpp and appends the CMake target once.
param([string]$GfxstreamRoot = 'D:\gfxstream-upstream')

$ErrorActionPreference = 'Stop'
$src = Join-Path $PSScriptRoot 'easydroid_post_harness.cpp'
$dst = Join-Path $GfxstreamRoot 'host\easydroid_post_harness.cpp'
$cmake = Join-Path $GfxstreamRoot 'host\CMakeLists.txt'
if (-not (Test-Path (Join-Path $GfxstreamRoot 'host'))) { throw "not a gfxstream checkout: $GfxstreamRoot" }
Copy-Item -LiteralPath $src -Destination $dst -Force
if (-not (Select-String -LiteralPath $cmake -SimpleMatch 'easydroid_post_harness' -Quiet)) {
    $block = @'

option(EASYDROID_BUILD_POST_HARNESS "Build EasyDroid host-only gfxstream post harness" ON)
if (WIN32 AND EASYDROID_BUILD_POST_HARNESS)
    add_executable(easydroid_post_harness easydroid_post_harness.cpp)
    target_link_libraries(
        easydroid_post_harness
        PRIVATE
        gfxstream_backend_static
        gfxstream_common_base
        gfxstream_host_common
        gfxstream_host_testing_oswindow_support
    )
    set_target_properties(
        easydroid_post_harness
        PROPERTIES
        RUNTIME_OUTPUT_DIRECTORY "${CMAKE_BINARY_DIR}"
    )
endif()
'@
    Add-Content -LiteralPath $cmake -Value $block -Encoding UTF8
    Write-Output "appended easydroid_post_harness target to $cmake"
}
Write-Output "installed $dst"
Write-Output 'Now build the gfxstream CMake build (e.g. D:\gfxstream-upstream\build.cmd).'
