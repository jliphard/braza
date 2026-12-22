#!/bin/sh
# Runs two modems through the simulated channel and sends a file from one to
# the other. Usage:
#
#   ./run_link.sh FILE [--mode ir|chase|discard] [--snr DB] [--doppler HZ]
#                      [--delay-ms MS] [--seed N] [--margin DB] [--port N] [--verbose]
#
# The received copy is written to FILE.received and compared with the original.
set -e
cd "$(dirname "$0")"
[ $# -ge 1 ] || { sed -n '2,8p' "$0"; exit 2; }
FILE=$1; shift
MODE=ir; SNR=10; DOPPLER=0.5; DELAY=1; SEED=1; PORT=7355; MARGIN=; QUIET=--quiet
while [ $# -gt 0 ]; do
  case $1 in
    --mode) MODE=$2; shift 2 ;;
    --snr) SNR=$2; shift 2 ;;
    --doppler) DOPPLER=$2; shift 2 ;;
    --delay-ms) DELAY=$2; shift 2 ;;
    --seed) SEED=$2; shift 2 ;;
    --margin) MARGIN="--margin $2"; shift 2 ;;
    --port) PORT=$2; shift 2 ;;
    --verbose) QUIET=; shift ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done
cargo build --release --quiet
BIN=target/release
$BIN/ratchet-channel --port "$PORT" --snr "$SNR" --doppler "$DOPPLER" --delay-ms "$DELAY" --seed "$SEED" --quiet &
CHAN=$!
trap 'kill $CHAN 2>/dev/null || true' EXIT
sleep 0.3
$BIN/ratchet-modem --role recv --channel 127.0.0.1:"$PORT" --mode "$MODE" $MARGIN --recv "$FILE.received" $QUIET &
RECV=$!
$BIN/ratchet-modem --role send --channel 127.0.0.1:"$PORT" --mode "$MODE" --send "$FILE" $QUIET
wait $RECV
if cmp -s "$FILE" "$FILE.received"; then
  echo "received file is identical to the original"
else
  echo "RECEIVED FILE DIFFERS" >&2; exit 1
fi
