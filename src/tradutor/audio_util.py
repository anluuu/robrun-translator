"""Tipos e utilitários de áudio compartilhados."""

from dataclasses import dataclass

import numpy as np
import soxr


@dataclass(frozen=True)
class Audio:
    amostras: np.ndarray  # float32, mono
    taxa: int

    @property
    def duracao_s(self) -> float:
        return len(self.amostras) / self.taxa if self.taxa else 0.0


def reamostrar(audio: Audio, taxa: int) -> Audio:
    if audio.taxa == taxa:
        return audio
    if len(audio.amostras) == 0:
        return Audio(np.zeros(0, np.float32), taxa)
    saida = soxr.resample(audio.amostras.astype(np.float32, copy=False), audio.taxa, taxa)
    return Audio(np.asarray(saida, dtype=np.float32), taxa)


def aplicar_volume(amostras: np.ndarray, volume: float) -> np.ndarray:
    return np.clip(amostras * np.float32(volume), -1.0, 1.0).astype(np.float32)
