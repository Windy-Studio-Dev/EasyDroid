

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