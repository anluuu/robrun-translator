"""Registra as DLLs CUDA/cuDNN instaladas pelos pacotes pip ``nvidia-*``.

Chame ``preparar_cuda()`` antes de importar ``faster_whisper`` ou ``ctranslate2``.
"""

import os
import site
import sys
from pathlib import Path

_registrados: set[str] = set()


def _pastas_bin_nvidia() -> list[Path]:
    bases = [Path(p) for p in site.getsitepackages()] + [Path(sys.prefix) / "Lib" / "site-packages"]
    pastas: list[Path] = []
    for base in bases:
        raiz = base / "nvidia"
        if raiz.is_dir():
            pastas.extend(sorted(p for p in raiz.glob("*/bin") if p.is_dir()))
    return pastas


def preparar_cuda() -> None:
    for pasta in _pastas_bin_nvidia():
        chave = str(pasta.resolve())
        if chave in _registrados:
            continue
        if hasattr(os, "add_dll_directory"):
            os.add_dll_directory(chave)
        os.environ["PATH"] = chave + os.pathsep + os.environ.get("PATH", "")
        _registrados.add(chave)
