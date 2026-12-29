#!/bin/bash
set -euo pipefail

if [ "$#" -lt 2 ]; then
  echo "usage: $0 <video_path> <out_dir>" >&2
  exit 2
fi

VIDEO="$1"
OUT="$2"
mkdir -p "$OUT"

ffprobe -v error -select_streams v:0 \
  -show_entries stream=width,height,r_frame_rate,avg_frame_rate,nb_frames \
  -show_entries format=duration \
  -of default=noprint_wrappers=1 "$VIDEO" > "$OUT/probe.txt"

ffmpeg -v error -y -i "$VIDEO" -fps_mode passthrough \
  -vf "scale=320:-1,tblend=all_mode=difference,signalstats,metadata=print:key=lavfi.signalstats.YAVG:file=$OUT/d.txt" \
  -f null -

awk '/pts_time:/{t=$3; sub(/pts_time:/,"",t)} /YAVG=/{split($0,a,"="); printf "%d %s %.3f\n", ++n, t, a[2]}' "$OUT/d.txt" \
  | sort -k3 -nr | awk 'NR <= 25' > "$OUT/spikes.txt"

DUR=$(awk -F= '/^duration=/{print $2}' "$OUT/probe.txt")
FPS=$(awk -v d="${DUR:-6}" 'BEGIN{f=12/d; if(f<0.5) f=0.5; if(f>4) f=4; printf "%.3f", f}')
ffmpeg -v error -y -i "$VIDEO" -vf "fps=$FPS,scale=480:-1,tile=4x3" -frames:v 1 "$OUT/sheet.png"

echo "=== PROBE ==="
cat "$OUT/probe.txt"
echo "=== TOP SPIKES (frame pts_time yavg) ==="
head -12 "$OUT/spikes.txt"
echo "sheet: $OUT/sheet.png"
