#!/system/bin/sh
# EasyDroid post-boot fixups:
#  - allow Lawnchair 12.1's hidden ContextWrapper.getUserId() usage
#  - start prebuilt Lawnchair, dismiss the one-time API-32 warning with Back
#  - fall back to EasyDroid Desktop if Lawnchair is not focused
# NOTE: do NOT unbind/rebind the virtio input devices here. That closes the
# host-side EventDevice pipes permanently (devices::virtio::input logs
# "input event source ... disconnected"), which breaks ALL input.
sleep 8

settings put global hidden_api_policy 0 2>/dev/null
echo "EASYDROID hidden_api_policy=$(settings get global hidden_api_policy 2>/dev/null)" > /dev/kmsg 2>/dev/null
setprop persist.sys.locale zh-CN 2>/dev/null
setprop persist.sys.timezone Asia/Shanghai 2>/dev/null
settings put system system_locales zh-CN 2>/dev/null
settings put global auto_time_zone 0 2>/dev/null
settings put global time_zone Asia/Shanghai 2>/dev/null
am broadcast -a android.intent.action.TIMEZONE_CHANGED >/dev/null 2>&1
am broadcast -a android.intent.action.LOCALE_CHANGED >/dev/null 2>&1
echo "EASYDROID locale=$(getprop persist.sys.locale) tz=$(getprop persist.sys.timezone) auto_tz=$(settings get global auto_time_zone) gtz=$(settings get global time_zone)" > /dev/kmsg 2>/dev/null
sleep 1

cmd package set-home-activity app.lawnchair/.LawnchairLauncher 2>/dev/null
am force-stop app.lawnchair 2>/dev/null
am start -n app.lawnchair/.LawnchairLauncher 2>/dev/null
echo "EASYDROID lawnchair restart rc=$?" > /dev/kmsg 2>/dev/null
sleep 7
input keyevent 4 2>/dev/null
sleep 1
input keyevent 4 2>/dev/null
sleep 1

focus=$(dumpsys window 2>/dev/null | grep -m1 mCurrentFocus)
echo "EASYDROID focus=$focus" > /dev/kmsg 2>/dev/null
case "$focus" in
    *app.lawnchair*)
        echo "EASYDROID lawnchair primary OK" > /dev/kmsg 2>/dev/null
        ;;
    *)
        echo "EASYDROID lawnchair unavailable, starting fallback desktop" > /dev/kmsg 2>/dev/null
        cmd package set-home-activity com.easydroid.launcher/.MainActivity 2>/dev/null
        am start -n com.easydroid.launcher/.MainActivity 2>/dev/null
        sleep 2
        echo "EASYDROID fallback focus=$(dumpsys window 2>/dev/null | grep -m1 mCurrentFocus)" > /dev/kmsg 2>/dev/null
        ;;
esac
# EasyDroid network + adb: see helpers below
# ---------------------------------------------------------------------------
# EasyDroid network + adb (2026-12-26): let Android's own Ethernet stack
# configure eth0: EthernetNetworkFactory -> IpClient DHCP -> NetworkAgent ->
# ConnectivityService -> IDnsResolver.setResolverConfiguration(netId, DNS).
#
# crosvm slirp (net_util/src/slirp/sys/windows/handler.rs) uses
# dhcp_start_addr=10.0.2.4, which is also the hostfwd target
# (127.0.0.1:5555 -> 10.0.2.4:5555).  Its DHCP hands out 10.0.2.4/24, gw
# 10.0.2.2 and DNS 10.0.2.3.
#
# Do NOT statically add 10.0.2.15/24, nor manual routes/rules: that adds a
# second address netd/ConnectivityService never learn about, so no resolver
# configuration is installed (ping IP works, DNS says unknown host) and the
# hostfwd lands on an address adbd does not use.
# ---------------------------------------------------------------------------
for i in 1 2 3 4 5 6; do [ -e /sys/class/net/eth0 ] && break; sleep 1; done
echo "EASYDROID netdevs=$(ls /sys/class/net 2>/dev/null | tr '\n' ' ')" > /dev/kmsg 2>/dev/null
ip link set eth0 up 2>/dev/null

# adbd reads service.adb.tcp.port once, at process start (adb/daemon/main.cpp:
# GetProperty("service.adb.tcp.port")). Set the property and restart adbd; it
# then listens on the same port the slirp hostfwd targets.
setprop service.adb.tcp.port 5555
setprop persist.adb.tcp.port 5555
setprop ctl.restart adbd
sleep 2
echo "EASYDROID adbprop=$(getprop service.adb.tcp.port) persist=$(getprop persist.adb.tcp.port) adbd=$(getprop init.svc.adbd)" > /dev/kmsg 2>/dev/null
echo "EASYDROID adbtcp=$(netstat -tln 2>/dev/null | grep ':5555 ' | tr '\n' ' ')" > /dev/kmsg 2>/dev/null

# Wait for DHCP to configure eth0 (normally already done by boot_completed).
i=0
while [ $i -lt 30 ]; do
    if ip -4 addr show eth0 2>/dev/null | grep -q 'inet '; then break; fi
    sleep 2
    i=$((i+1))
done
echo "EASYDROID net addr=$(ip -4 addr show eth0 2>/dev/null | tr '\n' ' ')" > /dev/kmsg 2>/dev/null
echo "EASYDROID net route=$(ip route 2>/dev/null | tr '\n' ' ')" > /dev/kmsg 2>/dev/null
echo "EASYDROID dnsprop=$(getprop net.dns1) $(getprop net.dns2) (informational only; Android 12 uses netd)" > /dev/kmsg 2>/dev/null

# Report DNS by name. Retry while ConnectivityService finishes installing the
# resolver configuration for the DHCP network (netId 100 on this setup).
ok=0
i=0
while [ $i -lt 20 ]; do
    out=$(ping -c 1 -W 3 www.baidu.com 2>&1)
    rc=$?
    echo "EASYDROID dnscheck[$i] rc=$rc: $(echo "$out" | tr '\n' ' ')" > /dev/kmsg 2>/dev/null
    [ $rc -eq 0 ] && { ok=1; break; }
    sleep 3
    i=$((i+1))
done
echo "EASYDROID dnsok=$ok" > /dev/kmsg 2>/dev/null
