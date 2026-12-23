#!/usr/bin/env bash
# Prints the text of one audio recording, transcribed locally on the CPU with
# NVIDIA Parakeet TDT 0.6B v3 (ONNX, German and English). Optional for OrbitBot's
# speech input: set TRANSCRIBE_COMMAND to this file. Needs ffmpeg and a Python
# environment with onnx-asr; see "Speech input" in docs/deploy.md.
set -euo pipefail

audio=${1:?usage: transcribe-parakeet.sh <audio file>}
venv=${PARAKEET_VENV:-/opt/orbitbot/parakeet}
wav=$(mktemp --suffix .wav)
trap 'rm -f "$wav"' EXIT

ffmpeg -nostdin -loglevel error -y -i "$audio" -ac 1 -ar 16000 "$wav"
"$venv/bin/python" - "$wav" <<'PY'
import sys
import onnx_asr

model = onnx_asr.load_model("nemo-parakeet-tdt-0.6b-v3")
print(model.recognize(sys.argv[1]))
PY
