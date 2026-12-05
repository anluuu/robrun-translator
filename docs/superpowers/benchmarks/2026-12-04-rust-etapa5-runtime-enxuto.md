# Stage 5 benchmark: trimmed runtime vs full dev runtime (2026-12-05)

Question: can the first run download only the DLLs the translator loads (no `nvrtc`, `nvJitLink`, `curand`,
`cufftw`, `nvblas`, TensorRT provider, and no `cudart` in `runtime\`), without losing speed?

Same machine as the earlier benchmarks (RTX 4060 8 GB, driver 621.14). Rob Run was **not** open.
`cargo build -p rrt-engine --release --bin benchmark`, then the binary was run with only the system PATH plus
`<data>\boot` (for `cudart64_12.dll`), with `CUDA_PATH` unset: the CUDA toolkit's `bin` (which also holds
`nvrtc`) was not reachable in either run, so the trimmed run could not find a missing DLL there.

- **full:** `RRT_DATA_DIR=%USERPROFILE%\.tts-robrun\rust-data` (every DLL copied during stage 1).
- **trimmed:** `RRT_DATA_DIR=%USERPROFILE%\.tts-robrun\trim-data`, hard links to the same files, with `runtime\`
  holding only the 10 `cudnn*64_9.dll`, `onnxruntime.dll`, `onnxruntime_providers_cuda.dll`,
  `onnxruntime_providers_shared.dll`, `cublas64_12.dll`, `cublasLt64_12.dll` and `cufft64_11.dll`.

## Results (ms, median/max; total = until the first chunk is synthesized)

| runtime | short (≤500) | medium (≤550) | long (≤900) | load + warm-up | VRAM (≤2000) | verdict |
|---|---|---|---|---|---|---|
| full | 323/351 | 367/395 | 468/527 | 7163 ms | +1660 MB | PASSOU |
| trimmed | 320/345 | 367/396 | 468/499 | 2777 ms | +1721 MB | PASSOU |

Medians are equal within 3 ms. VRAM is 61 MB (3.7 %) higher in the trimmed run, inside the +5 % bar and far
under the 2000 MB target. Load time is not comparable: the full run went first and paid the cold disk cache.

**Decision:** the trimmed set is enough; the `nvrtc` item stays out of the manifest.

## Unpacked sizes (what each download leaves on disk)

| item | files | bytes | source |
|---|---|---|---|
| cudnn | 10 × `cudnn*64_9.dll` | 1 086 320 736 | sum of the linked files |
| onnxruntime | 3 DLLs | 336 226 448 | sum of the linked files |
| cufft | `cufft64_11.dll` | 287 136 768 | linked file |
| cublas | `cublas64_12.dll` + `cublasLt64_12.dll` | 771 188 224 | dev copy (CUDA 12.9 toolkit); the 12.9.2.10 wheel's own numbers are checked in the end-to-end run |

The models are stored as downloaded (whisper 823 369 779, vad 885 098, kokoro 325 532 387, voices 28 214 398).
A fresh install asks for about 5.4 GB free: everything unpacked, plus the largest wheel while it is unpacked,
plus 1 GiB of slack (`setup::manifest::required_free`).
