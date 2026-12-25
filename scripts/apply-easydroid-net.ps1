# EasyDroid guest network setup (2026-12-26).
#
# Injects the pieces needed for guest networking into images-mini160:
#  1. /vendor/etc/permissions/android.hardware.ethernet.xml  -> declares
#     android.hardware.ethernet, so SystemServer starts EthernetService.
#     Without this the system has no ethernet service and DNS cannot work.
#  2. /vendor/bin/easydroid-reinput.sh network section:
#     eth0 up + static 10.0.2.15/24, default route via 10.0.2.2,
#     `ip rule add pref 100 from all lookup main` (Android policy routing
#     ignores the main table by default), ndc network registration,
#     ping logging, and adbd TCP on 5555.
#
# The script is idempotent: it only appends the network section when the boot
# script does not already contain the marker.

param(
    [string]$VendorImg = 'D:\crosvm-exp\images-mini160\vendor.img',
    [string]$ScriptsRoot = 'D:\easydroid\scripts'
)

$ErrorActionPreference = 'Stop'

function Write-Kmsg($msg) { Write-Host $msg }

function Convert-WslPath([string]$winPath) {
    # D:\a\b -> /mnt/d/a/b
    if ($winPath -match '^([A-Za-z]):') {
        $winPath = $winPath -replace '^([A-Za-z]):\\', '/mnt/$1/'
    }
    return $winPath -replace '\\', '/'
}

$backup = "$VendorImg.bak-before-easydroid-net"
if (-not (Test-Path $backup)) {
    Copy-Item -LiteralPath $VendorImg -Destination $backup -Force
    Write-Kmsg "backed up $VendorImg -> $backup"
}

# 1. ethernet feature permission XML
$xml = @'
<?xml version="1.0" encoding="utf-8"?>
<permissions>
    <feature name="android.hardware.ethernet" version="0" />
</permissions>
'@
$xmlPath = Join-Path $ScriptsRoot 'android.hardware.ethernet.xml'
[IO.File]::WriteAllText($xmlPath, $xml, (New-Object System.Text.UTF8Encoding($false)))
$cmds1 = @(
    'mkdir /etc/permissions',
    'write /mnt/d/easydroid/scripts/android.hardware.ethernet.xml /etc/permissions/android.hardware.ethernet.xml',
    'sif /etc/permissions/android.hardware.ethernet.xml mode 0100644',
    'sif /etc/permissions/android.hardware.ethernet.xml uid 0',
    'sif /etc/permissions/android.hardware.ethernet.xml gid 0'
)
$cmds1Path = Join-Path $ScriptsRoot 'inject-ethernet-feature.cmds'
[IO.File]::WriteAllText($cmds1Path, ($cmds1 -join "`n"), (New-Object System.Text.UTF8Encoding($false)))

# 2. boot script network section
$marker = 'EASYDROID netdevs'
$add = @'

# EasyDroid network (slirp defaults)
for i in 1 2 3 4 5 6; do [ -e /sys/class/net/eth0 ] && break; sleep 1; done
echo "EASYDROID netdevs=$(ls /sys/class/net 2>/dev/null | tr '\n' ' ')" > /dev/kmsg 2>/dev/null
ip link set eth0 up 2>/dev/null
ip addr add 10.0.2.15/24 dev eth0 2>/dev/null
ip route replace default via 10.0.2.2 dev eth0 onlink 2>&1 | while read l; do echo "EASYDROID routeadd: $l" > /dev/kmsg; done
ip rule add pref 100 from all lookup main 2>&1 | while read l; do echo "EASYDROID ruleadd: $l" > /dev/kmsg; done
ip route 2>&1 | while read l; do echo "EASYDROID route2: $l" > /dev/kmsg; done
setprop net.dns1 10.0.2.3 2>/dev/null
setprop net.dns2 8.8.8.8 2>/dev/null
ndc network create 100 2>&1 | while read l; do echo "EASYDROID netd: $l" > /dev/kmsg; done
ndc network interface add 100 eth0 2>&1 | while read l; do echo "EASYDROID netd: $l" > /dev/kmsg; done
ndc network default set 100 2>&1 | while read l; do echo "EASYDROID netd: $l" > /dev/kmsg; done
ndc network route add 100 eth0 0.0.0.0/0 10.0.2.2 2>&1 | while read l; do echo "EASYDROID netd: $l" > /dev/kmsg; done
ping -c 1 -W 2 10.0.2.2 2>&1 | while read l; do echo "EASYDROID pinggw: $l" > /dev/kmsg; done
ping -c 1 -W 2 8.8.8.8 2>&1 | while read l; do echo "EASYDROID ping8888: $l" > /dev/kmsg; done
ping -c 1 -W 3 www.baidu.com 2>&1 | while read l; do echo "EASYDROID pingdns: $l" > /dev/kmsg; done

# EasyDroid: expose adbd over TCP (slirp hostfwd 127.0.0.1:5555 -> 10.0.2.15:5555)
setprop service.adb.tcp.port 5555
setprop persist.adb.tcp.port 5555
setprop ctl.restart adbd
sleep 2
echo "EASYDROID adbprop=$(getprop service.adb.tcp.port) persist=$(getprop persist.adb.tcp.port)" > /dev/kmsg
'@

$cmds2 = @(
    'rm /bin/easydroid-reinput.sh',
    'write /mnt/d/easydroid/scripts/easydroid-reinput.sh /bin/easydroid-reinput.sh',
    'sif /bin/easydroid-reinput.sh mode 0100755',
    'sif /bin/easydroid-reinput.sh uid 0',
    'sif /bin/easydroid-reinput.sh gid 0'
)

# Download current boot script from the image, append if needed, write back.
$tmp = Join-Path $ScriptsRoot 'easydroid-reinput.sh'
Remove-Item -LiteralPath $tmp -Force -ErrorAction SilentlyContinue
wsl -d Ubuntu -- debugfs -R "cat /bin/easydroid-reinput.sh" (Convert-WslPath $VendorImg) 2>$null > $tmp
if (-not (Test-Path $tmp) -or (Get-Item $tmp).Length -lt 100) {
    Write-Kmsg "ERROR: could not read /bin/easydroid-reinput.sh from vendor.img"
    exit 2
}
$existing = [IO.File]::ReadAllText($tmp, [System.Text.Encoding]::UTF8)
if ($existing -notmatch [regex]::Escape($marker)) {
    [IO.File]::WriteAllText($tmp, ($existing.TrimEnd() + "`n" + $add), (New-Object System.Text.UTF8Encoding($false)))
    Write-Kmsg "appended network section to $tmp"
} else {
    Write-Kmsg "boot script already has network section; not modifying"
    exit 0
}
[IO.File]::WriteAllText((Join-Path $ScriptsRoot 'inject-easydroid-reinput.cmds'), ($cmds2 -join "`n"), (New-Object System.Text.UTF8Encoding($false)))

# Run the debugfs writes.
wsl -d Ubuntu -- debugfs -w -f /mnt/d/easydroid/scripts/inject-ethernet-feature.cmds (Convert-WslPath $VendorImg)
wsl -d Ubuntu -- debugfs -w -f /mnt/d/easydroid/scripts/inject-easydroid-reinput.cmds (Convert-WslPath $VendorImg)

Write-Kmsg "done: ethernet feature + boot script network section injected into $VendorImg"
