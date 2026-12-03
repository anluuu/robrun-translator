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


OPCOES_CUDA = {
    # Menos workspace do cuDNN: ~865MB de VRAM em vez de ~1,2GB, custando ~60ms.
    "arena_extend_strategy": "kSameAsRequested",
    "cudnn_conv_algo_search": "DEFAULT",
    "cudnn_conv_use_max_workspace": "0",
}


class Sintetizador:
    def __init__(self, arquivo_modelo: Path, arquivo_vozes: Path, voz: str, velocidade: float,
                 dispositivo: str = "cpu"):
        import onnxruntime as ort
        from kokoro_onnx import Kokoro

        if dispositivo == "cuda":
            from tradutor.cuda_dlls import preparar_cuda

            preparar_cuda()
            provedores = [("CUDAExecutionProvider", OPCOES_CUDA), "CPUExecutionProvider"]
        else:
            provedores = ["CPUExecutionProvider"]
        ort.set_default_logger_severity(3)  # só erros (os avisos de "Fallback mode" são esperados)
        opcoes = ort.SessionOptions()
        opcoes.log_severity_level = 3
        sessao = ort.InferenceSession(str(arquivo_modelo), sess_options=opcoes, providers=provedores)
        self.provedores: list[str] = sessao.get_providers()
        self._kokoro = Kokoro.from_session(sessao, str(arquivo_vozes))
        self.voz = voz
        self.velocidade = velocidade

    def sintetizar(self, texto: str, lang: str = "en-us", voz: str | None = None) -> Audio:
        amostras, taxa = self._kokoro.create(texto, voice=voz or self.voz, speed=self.velocidade, lang=lang)
        return Audio(np.asarray(amostras, dtype=np.float32).reshape(-1), int(taxa))

    def aquecer(self) -> None:
        self.sintetizar("Ready.")
