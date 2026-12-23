#!/bin/sh
# Sends a file from one modem to another through this computer's speaker and
# microphone. Both modems share the two devices. Usage:
#
#   ./run_acoustic.sh FILE [--mode ir|chase|discard] [--margin DB] [--start-level N] [--record WAV] [--quiet]
#
# Turn the speaker to a moderate volume first. Expect five-second bursts of
# hiss with a chirp at each end. The first run asks for microphone permission.
# The receiver learns its safety margin from results (--learn-margin), because
# echoes make the top speed levels less reliable than the measured SNR suggests.
# The received copy is written to FILE.received and compared with the original.
# Press Ctrl-C to stop.
set -e
cd "$(dirname "$0")"
[ $# -ge 1 ] || { sed -n '2,12p' "$0"; exit 2; }
FILE=$1; shift
MODE=ir; MARGIN=; LEVEL=2; QUIET=; RECORD=
while [ $# -gt 0 ]; do
  case $1 in
    --mode) MODE=$2; shift 2 ;;
    --margin) MARGIN="--margin $2"; shift 2 ;;
    --start-level) LEVEL=$2; shift 2 ;;
    --quiet) QUIET=--quiet; shift ;;
    --record) RECORD="--record $2"; shift 2 ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
done
cargo build --release --quiet -p ratchet-modem --features soundcard
BIN=target/release
$BIN/ratchet-modem --role recv --audio --mode "$MODE" $MARGIN --learn-margin --recv "$FILE.received" $RECORD $QUIET &
RECV=$!
trap 'kill $RECV 2>/dev/null || true' EXIT INT
sleep 1
$BIN/ratchet-modem --role send --audio --mode "$MODE" --start-level "$LEVEL" --send "$FILE" $QUIET
wait $RECV
trap - EXIT INT
if cmp -s "$FILE" "$FILE.received"; then
  echo "received file is identical to the original"
else
  echo "RECEIVED FILE DIFFERS" >&2; exit 1
fi
