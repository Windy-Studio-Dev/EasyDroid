param(
    [ValidateSet(1280,1600,1024,1920)][int]$Width = 1280,
    [ValidateSet(720,900,576,1080)][int]$Height = 720,
    [ValidateSet('1280x720','1600x900','1024x576','1920x1080')][string]$Mode,
    [int]$Density = 0,
    [int]$RamMb = 3072,
    [int]$Cores = 4,
    [switch]$HwVulkan
)

$ErrorActionPreference = 'Stop'

if ($Mode) {
    $parts = $Mode.Split('x')
    $Width = [int]$parts[0]
    $Height = [int]$parts[1]
}

if (($Width -eq 1280 -and $Height -ne 720) -or
    ($Width -eq 1600 -and $Height -ne 900) -or
    ($Width -eq 1024 -and $Height -ne 576) -or
    ($Width -eq 1920 -and $Height -ne 1080)) {
    throw "Unsupported resolution pair: ${Width}x${Height}"
}

$running = @(Get-Process crosvm* -ErrorAction SilentlyContinue)
if ($running.Count -ne 0) {
    throw "Refusing to start: $($running.Count) crosvm process(es) already running"
}

# Read-only shared images are only referenced. vendor.img (HWC config) and
# userdata.img (writable state) are private copies for this resolution.
$sourceImg = 'D:\crosvm-exp\images-mini160'
$base = "D:\crosvm-exp\private-multires-${Width}x${Height}"
$privateImg = Join-Path $base 'images'
$logs = Join-Path $base 'logs'
New-Item -ItemType Directory -Force $privateImg, $logs | Out-Null

foreach ($name in 'system.img','userdata.img','product.img','system_ext.img','kernel-ranchu') {
    if (-not (Test-Path (Join-Path $sourceImg $name))) {
        throw "Missing source image: $sourceImg\$name"
    }
}
Copy-Item -LiteralPath (Join-Path $sourceImg 'userdata.img') -Destination (Join-Path $privateImg 'userdata.img') -Force

# Private vendor.img copy only. Never rewrite the shared image.
# GuestComposer::createDisplays() takes its primary display config from
# getDisplayConfigsFromSystemProp() when ro.hardware.hwc=guest. That function
# reads this 5-int-per-display property (displayId,width,height,dpiX,dpiY).
$vendor = Join-Path $privateImg 'vendor.img'
Copy-Item -LiteralPath (Join-Path $sourceImg 'vendor.img') -Destination $vendor -Force
$vendorBytes = [IO.File]::ReadAllBytes($vendor)
$latin1 = [Text.Encoding]::GetEncoding(28591)
$vendorText = $latin1.GetString($vendorBytes)
$oldDisplay = 'hwservicemanager.external.displays=0,1280,720,160,160'
$newDisplay = "hwservicemanager.external.displays=0,$Width,$Height,160,160"
$index = $vendorText.IndexOf($oldDisplay, [StringComparison]::Ordinal)
if ($index -lt 0 -and ($Width -ne 1280 -or $Height -ne 720)) {
    throw 'Vendor HWC display property was not found in the private vendor.img copy'
}
$matches = 0
while ($index -ge 0) {
    [Array]::Copy($latin1.GetBytes($newDisplay), 0, $vendorBytes, $index, $newDisplay.Length)
    $matches++
    $index = $vendorText.IndexOf($oldDisplay, $index + $oldDisplay.Length, [StringComparison]::Ordinal)
}

if ($Density -gt 0) {
    if ($Density -lt 100 -or $Density -gt 999) { throw 'Density must be a 3-digit dpi value' }
    $oldDensity = 'ro.sf.lcd_density=320'
    $newDensity = "ro.sf.lcd_density=$Density"
    $densityIndex = $vendorText.IndexOf($oldDensity, [StringComparison]::Ordinal)
    if ($densityIndex -lt 0) { throw 'ro.sf.lcd_density=320 was not found in vendor build.prop' }
    [Array]::Copy($latin1.GetBytes($newDensity), 0, $vendorBytes, $densityIndex, $newDensity.Length)
}
[IO.File]::WriteAllBytes($vendor, $vendorBytes)

$crosvm = 'D:\crosvm-src\target\debug\crosvm.exe'
if (-not (Test-Path $crosvm)) {
    $crosvm = 'D:\crosvm-exp\crosvm-battery\crosvm.exe'
}
if (-not (Test-Path $crosvm)) { throw 'No crosvm binary found' }

$nvIcd = 'C:\Windows\System32\DriverStore\FileRepository\nv_dispi.inf_amd64_58519edca6172ba9\nv-vk64.json'
if ($HwVulkan) {
    $env:PATH = "D:\crosvm-exp\gfxstream_original;D:\crosvm-exp\angle27045_vk;C:\Windows\System32;C:\Windows"
    $env:ANGLE_DEFAULT_PLATFORM = 'vulkan'
    $env:VK_LOADER_LAYERS_DISABLE = '~implicit~'
    $env:EASYDROID_NO_DIRECT_COMPOSITION = '1'
    $gpuSpec = "backend=gfxstream,egl=true,glx=false,gles=true,surfaceless=true,vulkan=true,wsi=vk,displays=[[mode=windowed[$Width,$Height],hidden=false,refresh-rate=60]]"
} else {
    $env:PATH = "D:\crosvm-exp\angle27045;D:\crosvm-exp\gfxstream-new;D:\gfxstream-upstream\out;D:\Android\Sdk\emulator\lib64;D:\Android\Sdk\emulator\lib64\gles_angle;D:\Android\Sdk\emulator\lib64\gles_swiftshader;D:\Android\Sdk\emulator\lib64\vulkan;$env:PATH"
    # Same as the known-good software run (memtest-lowmem/run-lowmem.ps1):
    # leave ANGLE_DEFAULT_PLATFORM unset so ANGLE picks its default backend.
    Remove-Item Env:ANGLE_DEFAULT_PLATFORM -ErrorAction SilentlyContinue
    $gpuSpec = "backend=gfxstream,egl=true,glx=false,gles=true,surfaceless=true,vulkan=false,displays=[[mode=windowed[$Width,$Height],hidden=false,refresh-rate=60]]"
}
$env:VK_ICD_FILENAMES = $nvIcd
$env:VK_DRIVER_FILES = $nvIcd
$env:EASYDROID_SCALE_LETTERBOX = '1'
$env:EASYDROID_SCALE_CLIENT_FIT = '1'

$servicePipe = "\\.\pipe\easydroid-multires-$Width-$Height"
$consolePipe = "\\.\pipe\easydroid-multires-console-$Width-$Height"
$hvc0 = Join-Path $logs 'hvc0.log'
$hvc1 = Join-Path $logs 'hvc1.log'

$arguments = @(
    '--log-level','warn','run-mp','--hypervisor','whpx','--disable-sandbox',
    '--logs-directory',$logs,'-m',"$RamMb",'-c',"$Cores",'-s',$servicePipe,
    '--gpu',$gpuSpec,
    '--input','mouse[path=dummy]',
    '--input',"multi-touch[path=dummy,width=$Width,height=$Height]",
    '--battery','type=goldfish',
    '-b',"ro=true,sparse=false,path=$(Join-Path $sourceImg 'system.img')",
    '-b',"ro=true,sparse=false,path=$vendor",
    '-b',"ro=false,sparse=false,path=$(Join-Path $privateImg 'userdata.img')",
    '-b',"ro=true,sparse=false,path=$(Join-Path $sourceImg 'product.img')",
    '-b',"ro=true,sparse=false,path=$(Join-Path $sourceImg 'system_ext.img')",
    '-i','D:\crosvm-exp\mini-init-ramfs.img',
    '-p',"panic=-1 console=ttyS0 earlycon=uart8250,io,0x3f8 console=ttyS0,115200n8 loglevel=3 androidboot.verbose=1 androidboot.hardware=ranchu androidboot.selinux=permissive androidboot.console=ttyS0 androidboot.logcat=*:w androidboot.hardwareegl=emulation androidboot.qemu.gltransport.name=virtio-gpu-asg virtio_gpu.virglhack=0",
    '--serial',"type=namedpipe,path=$consolePipe,console,earlycon",
    '--serial',"type=file,path=$hvc0,hardware=virtio-console,name=console",
    '--serial',"type=file,path=$hvc1,hardware=virtio-console,name=logcat,num=2",
    '--log-file',(Join-Path $logs 'crosvm.log'),
    (Join-Path $sourceImg 'kernel-ranchu')
)

$meta = "mode=${Width}x${Height} density=$Density ramMb=$RamMb cores=$Cores hwVulkan=$([bool]$HwVulkan) crosvm=$crosvm vendor=$vendor vendor_property_matches=$matches"
Set-Content -LiteralPath (Join-Path $base 'meta.txt') -Value $meta -NoNewline

Write-Output "Starting private mode ${Width}x${Height}; vendor=$vendor; logs=$logs"
# Piping keeps PowerShell attached to the GUI-subsystem crosvm process; without
# it `& crosvm` returns immediately (the same pattern the old run scripts use).
# stderr must not be treated as terminating when crosvm logs warnings there.
$ErrorActionPreference = 'Continue'
& $crosvm @arguments 2>&1 | ForEach-Object { Write-Output "CROSVM: $_" }
