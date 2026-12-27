#!/usr/bin/env bash
# Pin the driver and both child probes to one allowed logical CPU on Linux.
set -euo pipefail
dir=${1:?supply binary directory}
input=${2:?supply uncompressed input}
shift 2
cpu=$(awk '/^Cpus_allowed_list:/ {print $2}' /proc/self/status)
cpu=${cpu##*[-,]}
rounds=9 samples=200000 chunk=1024 tail=false output=timings.json
while (( $# )); do
  case "$1" in
    --cpu) cpu=$2 ;;
    --rounds) rounds=$2 ;;
    --samples) samples=$2 ;;
    --chunk) chunk=$2 ;;
    --output) output=$2 ;;
    --gate-tail) tail=true; shift; continue ;;
    *) echo "unknown option $1" >&2; exit 2 ;;
  esac
  shift 2
done
for n in "$cpu" "$rounds" "$samples" "$chunk"; do
  [[ $n =~ ^(0|[1-9][0-9]*)$ ]] || { echo "invalid number $n" >&2; exit 2; }
done
if (( rounds < 5 || chunk < 1 || samples < 100000 )) || { [[ $tail == true ]] && (( samples < 1000000 )); }; then
  echo 'Need >=5 rounds, positive chunk and >=100k pushes (1M with --gate-tail)' >&2
  exit 2
fi
digest=$(sha256sum < "$input")
exec taskset -c "$cpu" "$dir/check" "$dir" "$input" "$cpu" "$rounds" "$samples" "$chunk" "$tail" "${digest%% *}" "$output"
