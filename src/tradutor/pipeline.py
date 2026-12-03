"""Encadeia: gravação → tradução → síntese → fila de reprodução."""

import queue
import threading
import time
from dataclasses import dataclass
from typing import Callable, Literal

from tradutor.audio_util import Audio
from tradutor.config import Config
from tradutor.filtros import curto_demais, motivo_descarte
from tradutor.voz import dividir_trechos

Estado = Literal["pronto", "gravando", "traduzindo", "falando", "ignorado", "erro"]


@dataclass(frozen=True)
class Notificacao:
    estado: Estado
    pt: str | None = None
    en: str | None = None
    latencia_ms: int | None = None
    motivo: str | None = None


class Pipeline:
    def __init__(
        self,
        tradutores: dict,
        sintetizador,
        fila,
        config: Config,
        notificar: Callable[[Notificacao], None],
        relogio: Callable[[], float] = time.monotonic,
    ):
        self._tradutores = tradutores
        self._sint = sintetizador
        self._fila = fila
        self._config = config
        self._notificar = notificar
        self._relogio = relogio
        self.modo = config.modo
        self._trabalho: queue.Queue = queue.Queue()
        self._thread = threading.Thread(target=self._trabalhar, daemon=True)
        self._thread.start()

    def processar(self, audio: Audio, t_soltou: float) -> None:
        self._trabalho.put((audio, t_soltou, self.modo))

    def aguardar(self) -> None:
        self._trabalho.join()
        self._fila.aguardar()

    def parar(self) -> None:
        self._trabalho.put(None)
        self._thread.join(timeout=5)

    def _trabalhar(self) -> None:
        while True:
            item = self._trabalho.get()
            try:
                if item is None:
                    return
                try:
                    self._processar_um(*item)
                except Exception as e:  # noqa: BLE001 - o worker não pode morrer
                    self._notificar(Notificacao("erro", motivo=str(e)))
            finally:
                self._trabalho.task_done()

    def _processar_um(self, audio: Audio, t_soltou: float, modo: int) -> None:
        c = self._config
        if curto_demais(audio.duracao_s, c.duracao_minima_s):
            self._notificar(Notificacao("ignorado", motivo="curto"))
            return
        self._notificar(Notificacao("traduzindo"))
        r = self._tradutores[modo].traduzir(audio)
        motivo = motivo_descarte(r.texto_reconhecido, r.prob_sem_fala, c.limite_sem_fala)
        if motivo:
            self._notificar(Notificacao("ignorado", pt=r.pt, en=r.en, motivo=motivo))
            return
        def ao_iniciar() -> None:
            latencia = round((self._relogio() - t_soltou) * 1000)
            self._notificar(Notificacao("falando", pt=r.pt, en=r.en, latencia_ms=latencia))

        # Por trechos: o primeiro já toca enquanto os seguintes são sintetizados.
        for i, trecho in enumerate(dividir_trechos(r.en)):
            self._fila.enfileirar(self._sint.sintetizar(trecho), ao_iniciar if i == 0 else None)
