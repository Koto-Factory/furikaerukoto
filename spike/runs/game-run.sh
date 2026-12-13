#!/bin/bash
# Spike #6 game measurements. Run from spike/. Game must be running on DP-1.
set -u
B=./target/release/spike-capture
gpu() { cat /sys/class/drm/card1/device/gpu_busy_percent; }
echo "== phase A: game only, 30 s baseline (note your in-game FPS now)"
: > runs/game-baseline.csv
for i in $(seq 30); do echo "$i,$(gpu),$(cat /sys/class/drm/card1/device/vcn_busy_percent)" >> runs/game-baseline.csv; sleep 1; done
echo "== phase B: 1080p60 capture, 80 s (note FPS; press Ctrl+Shift+F9 once after ~65 s)"
SPIKE_DEBUG= $B --seconds 60 --save-at 70 --run-for 80 --out runs/clips --stats runs/game-1080.csv > runs/game-1080.log 2>&1
echo "== phase C: 1440p60 (upscaled in vapostproc), 80 s (note FPS)"
$B --scale 2560x1440 --seconds 60 --save-at 70 --run-for 80 --out runs/clips --stats runs/game-1440.csv > runs/game-1440.log 2>&1
echo "== phase D: 1080p60 forced CPU copy, 30 s (control)"
$B --copy --run-for 30 --out runs/clips --stats runs/game-copy.csv > runs/game-copy.log 2>&1
echo "== done"
