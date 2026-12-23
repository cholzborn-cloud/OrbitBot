# Speech input for OrbitBot: a local speech model with ONNX Runtime on the CPU. Reads one
# audio recording on stdin and prints its text; no network at run time. The server installer
# builds it in the background; Einstellungen → Spracheingabe can build it again
# (POST /api/speech/install).
#
# SPEECH_MODEL=auto picks the model from the server's memory and processor cores while
# building (measured on a 2-core AMD EPYC VPS, 8 s of speech, model already loaded):
#   less than 3 GB memory            whisper-base, int8        ~110 MB  2.4 s
#   normal server                    Parakeet TDT 0.6B v3, int8 ~670 MB  0.7 s
#   8+ cores and 16+ GB memory       Parakeet TDT 0.6B v3       ~2.5 GB  full precision
# Parakeet v3 and Whisper understand German and English.
FROM python:3.12-slim
ARG SPEECH_MODEL=auto
# Like the sandbox image: a dropped line ends no download, and a list that did not load is an error.
RUN printf '%s\n' 'APT::Update::Error-Mode "any";' 'Acquire::Retries "5";' \
       'Acquire::http::Timeout "30";' 'Acquire::https::Timeout "30";' > /etc/apt/apt.conf.d/80orbitbot-downloads \
    && apt-get update && apt-get install -y --no-install-recommends ffmpeg \
    && rm -rf /var/lib/apt/lists/*
RUN timeout 1800 pip install --no-cache-dir --retries 10 --timeout 30 'onnx-asr[cpu,hub]'
ENV HF_HOME=/opt/speech-models
# Choose and download the model while building, so transcribing never needs the network.
RUN set -eu; \
    model=$SPEECH_MODEL; \
    if [ "$model" = auto ]; then \
        mem_mb=$(awk '/^MemTotal:/ {print int($2 / 1024)}' /proc/meminfo); \
        cores=$(nproc); \
        if [ "$mem_mb" -lt 3000 ]; then model=whisper-base:int8; \
        elif [ "$cores" -ge 8 ] && [ "$mem_mb" -ge 15000 ]; then model=nemo-parakeet-tdt-0.6b-v3; \
        else model=nemo-parakeet-tdt-0.6b-v3:int8; fi; \
        echo "Speech model for ${cores} cores and ${mem_mb} MB: $model"; \
    fi; \
    echo "$model" > /etc/orbitbot-speech-model; \
    export HF_HUB_DOWNLOAD_TIMEOUT=60; \
    for pause in 15 30 0; do \
        timeout 3600 python -c 'import onnx_asr; n, _, q = open("/etc/orbitbot-speech-model").read().strip().partition(":"); onnx_asr.load_model(n, quantization=q or None)' && exit 0; \
        sleep "$pause"; \
    done; \
    exit 1
ENV HF_HUB_OFFLINE=1
COPY --chmod=755 <<'EOF' /usr/local/bin/transcribe
#!/bin/sh
set -e
cat > /tmp/in
ffmpeg -nostdin -loglevel error -y -i /tmp/in -ac 1 -ar 16000 /tmp/in.wav
exec python - <<'PY'
import onnx_asr
name, _, quantization = open("/etc/orbitbot-speech-model").read().strip().partition(":")
print(onnx_asr.load_model(name, quantization=quantization or None).recognize("/tmp/in.wav"))
PY
EOF
ENTRYPOINT ["/usr/local/bin/transcribe"]
# An old, unnamed one is OrbitBot's own to remove (install-server.sh, cron.rs).
LABEL orbitbot.image=speech
