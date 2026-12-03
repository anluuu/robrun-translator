"""Síntese de voz com Kokoro (onnxruntime na CPU)."""

import re
from pathlib import Path

import numpy as np

from tradutor.audio_util import Audio

MIN_PALAVRAS_TRECHO = 3


def dividir_trechos(texto: str) -> list[str]:
    """Quebra o texto em frases/orações para a voz começar a tocar mais cedo.

    Trechos com menos de 3 palavras são juntados ao seguinte (ou ao anterior, se for o último).
    """
    pedacos = [p.strip() for p in re.split(r"(?<=[.!?;,])\s+", texto.strip()) if p.strip()]
    trechos: list[str] = []
    pendente = ""
    for p in pedacos:
        atual = f"{pendente} {p}".strip()
        if len(atual.split()) < MIN_PALAVRAS_TRECHO:
            pendente = atual
        else:
            trechos.append(atual)
            pendente = ""
    if pendente:
        if trechos:
            trechos[-1] = f"{trechos[-1]} {pendente}"
        else:
            trechos.append(pendente)
    return trechos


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
