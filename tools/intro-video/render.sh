#!/bin/sh
# Rebuild the introduction film and everything the site needs from it.
#
#   tools/intro-video/render.sh            the full film: 1920x1080, 30 frames a second
#   tools/intro-video/render.sh --draft    a quick look: 960x540, 10 frames a second, to out/draft.mp4
#   tools/intro-video/render.sh --720      1280x720, 30 frames a second, if the full size takes too long
#
# Writes site/assets/video/nafs-aql-intro.mp4 (H.264) and .webm (VP9), intro-poster.jpg, intro.en.vtt and
# site/assets/img/social-card.png. A stopped run continues where it left off.
set -eu
cd "$(dirname "$0")"
FFMPEG="${FFMPEG:-/usr/local/bin/ffmpeg}"
OUT=../../site/assets/video
mkdir -p out "$OUT"

case "${1:-}" in
  --draft)
    python3 render.py --scale 0.5 --fps 10 --out out/draft-frames
    "$FFMPEG" -y -loglevel error -framerate 10 -i out/draft-frames/%05d.jpg -c:v libx264 -preset veryfast -crf 24 -pix_fmt yuv420p out/draft.mp4
    echo "draft: tools/intro-video/out/draft.mp4"
    exit 0 ;;
  --720) SCALE=0.6666667; SIZE=1280x720 ;;
  *) SCALE=1; SIZE=1920x1080 ;;
esac

FRAMES="out/frames-$SIZE"
python3 render.py --scale "$SCALE" --fps 30 --out "$FRAMES" --assets "$OUT"

# H.264 for every browser; yuv420p in video range (the frames are full-range JPEG) and faststart so that it
# plays while it downloads.
"$FFMPEG" -y -loglevel error -framerate 30 -i "$FRAMES/%05d.jpg" -an -c:v libx264 -preset slow -crf 25 -profile:v high \
  -vf "scale=$SIZE:flags=lanczos:in_range=full:out_range=tv,format=yuv420p" -color_range tv -g 60 -movflags +faststart "$OUT/nafs-aql-intro.mp4"
# VP9 as the smaller alternative.
"$FFMPEG" -y -loglevel error -framerate 30 -i "$FRAMES/%05d.jpg" -an -c:v libvpx-vp9 -b:v 0 -crf 42 -row-mt 1 -cpu-used 3 \
  -vf "scale=$SIZE:in_range=full:out_range=tv,format=yuv420p" -color_range tv -g 120 "$OUT/nafs-aql-intro.webm"
ls -l "$OUT"
