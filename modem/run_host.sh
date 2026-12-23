#!/bin/sh
# Two modems, each run by the example host program, through the simulated
# ionosphere: station W6AAA calls K7BBB, each sends the other a file.
#
#   ./run_host.sh FILE_A FILE_B [--snr DB] [--doppler HZ] [--seed N] [--verbose]
#
# Needs Python 3 with:  pip install grpcio-tools
set -e
cd "$(dirname "$0")"
[ $# -ge 2 ] || { sed -n '2,8p' "$0"; exit 2; }
A=$1; B=$2; shift 2
SNR=10; DOPPLER=0.5; SEED=1; PORT=7355; QUIET=--quiet
while [ $# -gt 0 ]; do
  case $1 in
    --snr) SNR=$2; shift 2 ;;
    --doppler) DOPPLER=$2; shift 2 ;;
    --seed) SEED=$2; shift 2 ;;
    --port) PORT=$2; shift 2 ;;
    --verbose) QUIET=; shift ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done
cargo build --release --quiet
BIN=target/release
# Real time: the host programs live in real time, so the radio must too.
$BIN/ratchet-channel --port "$PORT" --snr "$SNR" --doppler "$DOPPLER" --seed "$SEED" --realtime --quiet &
PIDS=$!
trap 'kill $PIDS 2>/dev/null || true' EXIT
sleep 0.3
$BIN/ratchet-modem --host-port 7300 --station 0 --channel 127.0.0.1:"$PORT" $QUIET &
PIDS="$PIDS $!"
$BIN/ratchet-modem --host-port 7301 --station 1 --channel 127.0.0.1:"$PORT" $QUIET &
PIDS="$PIDS $!"
sleep 0.3
python3 host-example/ratchet_host.py --port 7301 --mycall K7BBB --send "$B" --recv "$A.received" &
LISTENER=$!
sleep 0.5
python3 host-example/ratchet_host.py --port 7300 --mycall W6AAA --call K7BBB --send "$A" --recv "$B.received"
wait $LISTENER
if cmp -s "$A" "$A.received" && cmp -s "$B" "$B.received"; then
  echo "both files arrived identical to the originals"
else
  echo "A RECEIVED FILE DIFFERS" >&2; exit 1
fi
