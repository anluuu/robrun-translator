"""Síntese de voz com Kokoro (onnxruntime na CPU)."""

from pathlib import Path

import numpy as np

from tradutor.audio_util import Audio


class Sintetizador:
    def __init__(self, arquivo_modelo: Path, arquivo_vozes: Path, voz: str, velocidade: float):
        from kokoro_onnx import Kokoro

        self._kokoro = Kokoro(str(arquivo_modelo), str(arquivo_vozes))
        self.voz = voz
        self.velocidade = velocidade

    def sintetizar(self, texto: str, lang: str = "en-us", voz: str | None = None) -> Audio:
        amostras, taxa = self._kokoro.create(texto, voice=voz or self.voz, speed=self.velocidade, lang=lang)
        return Audio(np.asarray(amostras, dtype=np.float32).reshape(-1), int(taxa))

    def aquecer(self) -> None:
        self.sintetizar("Ready.")
