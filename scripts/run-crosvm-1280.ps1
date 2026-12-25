param([switch]$HwVulkan,[int]$RamMb=3072,[int]$Cores=4)
& (Join-Path $PSScriptRoot 'run-crosvm-multires.ps1') -Mode '1280x720' -RamMb $RamMb -Cores $Cores -HwVulkan:$HwVulkan
