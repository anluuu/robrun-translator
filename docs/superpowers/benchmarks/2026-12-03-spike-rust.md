# Spike: Rust vs Python pipeline (2026-12-03)

Throwaway spike at `%USERPROFILE%\.tts-robrun\spike-rust` (not in the repo). Goal: check whether a Rust
rewrite keeps the time from releasing T to the first audio.

## Setup

| | Python (v0.1-python) | Rust spike |
|---|---|---|
| Speech → English | faster-whisper `medium`, int8_float16, CUDA | whisper.cpp via `whisper-rs` 0.16, `ggml-medium-q8_0`, CUDA, flash attention |
| Text → phonemes | phonemizer + espeak-ng | espeak-ng.dll loaded with `libloading`, same post-processing |
| Phonemes → speech | kokoro-onnx, onnxruntime-gpu 1.22, CUDA | `ort` 2.0.0-rc.15 (load-dynamic, same onnxruntime 1.22 DLLs), CUDA |
| Voice | am_michael | am_michael |

Same machine (RTX 4060 8 GB, driver 621.14), same fixtures, 5 repeats each, measured back to back.
Neither run had VAD (the Python benchmark goes through `vad_filter`, the spike does not).

## Results (ms, median/max; total = until the first chunk is synthesized)

| phrase | Python asr | Rust asr | Python tts | Rust tts | **Python total** | **Rust total** |
|---|---|---|---|---|---|---|
| pt_curta (1.75 s) | 324/395 | 213/222 | 253/322 | 230/289 | **577/718** | **444/508** |
| pt_media (3.56 s) | 422/472 | 292/311 | 218/303 | 200/242 | **640/775** | **493/552** |
| pt_longa (5.95 s) | 657/686 | 414/419 | 391/439 | 537/561 | **1059/1125** | **954/972** |

VRAM delta after loading: Python 1890 MB, Rust 1736 MB. Rust load + warm-up: 5.6 s.

## Findings

- Phonemes from the Rust espeak binding are identical to Python's on the 4 reference sentences.
- whisper.cpp is ~35% faster than faster-whisper here, and it varies less between runs.
- Kokoro time is the same model on the same runtime. The long phrase is slower in Rust only because
  whisper.cpp left out a comma ("...behind the big box wait for me..."), so the first chunk was the
  whole sentence.
- Translations differ slightly between the two Whisper builds ("Be careful" vs "careful").

## Open for the real build

- Ship onnxruntime + CUDA/cuDNN DLLs with the app (the spike borrowed them from the Python venv).
- espeak-ng is GPL-3: shipping its DLL is fine for friends, but note the license.
- Add VAD (whisper.cpp has a Silero VAD) and a smarter first chunk when there is no punctuation.
