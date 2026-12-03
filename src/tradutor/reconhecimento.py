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

    def _rodar(self, audio: Audio, task: str, dica: str | None, vad: bool = True) -> ResultadoAsr:
        a = reamostrar(audio, TAXA_WHISPER)
        segmentos, _ = self._modelo.transcribe(
            a.amostras,
            language="pt",
            task=task,
            beam_size=self.beam_size,
            vad_filter=vad,
            condition_on_previous_text=False,
            without_timestamps=True,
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
        # Sem VAD: com ele o áudio de aquecimento seria descartado e o decoder nunca rodaria.
        ruido = Audio((np.random.default_rng(0).standard_normal(TAXA_WHISPER * 2) * 0.01).astype(np.float32),
                      TAXA_WHISPER)
        for _ in range(2):
            self._rodar(ruido, "translate", None, vad=False)
            self._rodar(ruido, "transcribe", None, vad=False)
