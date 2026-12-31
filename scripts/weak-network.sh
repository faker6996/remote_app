#!/usr/bin/env bash
# Measures the connection on simulated weak networks (Linux, no root needed). Three delays are
# shown: median, 95th percentile, largest. With FILE=1 a file is sent at the same time.
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release -p rd-transport --example netbench
program=$PWD/target/release/examples/netbench

measure() { # name, round trip in ms, options of netem
    RTT=$2 unshare --user --map-root-user --net bash -c "
        ip link set lo up
        ip link add d0 type dummy
        ip addr add 10.9.0.1/24 dev d0
        ip link set d0 up
        tc qdisc add dev lo root netem $3 limit 1000
        exec timeout 60 '$program'" | sed "s|^|$(printf '%-22s' "$1")|"
}

# Each one has a network of its own, so they do not disturb each other
{
    measure "office" 2 "delay 1ms rate 100mbit" &
    measure "4G" 60 "delay 30ms rate 20mbit" &
    measure "4G, 1% lost" 60 "delay 30ms loss 1% rate 20mbit" &
    measure "4G, 3% lost" 80 "delay 40ms loss 3% rate 10mbit" &
    measure "Wi-Fi, lost in bursts" 60 "delay 30ms loss gemodel 0.3% 20% 80% 0% rate 15mbit" &
    measure "slow, 1.5 Mbit/s" 80 "delay 40ms rate 1500kbit" &
    wait
} | sort
