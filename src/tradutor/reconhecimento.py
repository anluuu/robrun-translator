"""Reconhecimento/tradução de fala com faster-whisper (CTranslate2 na GPU)."""

from dataclasses import dataclass

import numpy as np

from tradutor.audio_util import Audio, reamostrar
from tradutor.cuda_dlls import preparar_cuda

TAXA_WHISPER = 16000


@dataclass(frozen=True)
class ResultadoAsr:
    texto: str
    prob_sem_fala: float


class Reconhecedor:
    def __init__(self, modelo: str, compute_type: str, beam_size: int, device: str = "cuda"):
        preparar_cuda()
        from faster_whisper import WhisperModel

        self._modelo = WhisperModel(modelo, device=device, compute_type=compute_type)
        self.beam_size = beam_size

    def _rodar(self, audio: Audio, task: str, dica: str | None) -> ResultadoAsr:
        a = reamostrar(audio, TAXA_WHISPER)
        segmentos, _ = self._modelo.transcribe(
            a.amostras,
            language="pt",
            task=task,
            beam_size=self.beam_size,
            vad_filter=True,
            condition_on_previous_text=False,
            initial_prompt=dica,
        )
        segmentos = list(segmentos)
        if not segmentos:
            return ResultadoAsr("", 1.0)
        texto = " ".join(s.text.strip() for s in segmentos).strip()
        prob = float(np.mean([s.no_speech_prob for s in segmentos]))
        return ResultadoAsr(texto, prob)

    def traduzir(self, audio: Audio, dica: str | None) -> ResultadoAsr:
        return self._rodar(audio, "translate", dica)

    def transcrever(self, audio: Audio, dica: str | None) -> ResultadoAsr:
        return self._rodar(audio, "transcribe", dica)

    def aquecer(self) -> None:
        silencio = Audio(np.zeros(TAXA_WHISPER, np.float32), TAXA_WHISPER)
        self.traduzir(silencio, None)
        self.transcrever(silencio, None)
