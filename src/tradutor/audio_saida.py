"""Reprodução simultânea no CABLE (jogo) e no fone, com fila FIFO."""

import queue
import threading
from typing import Callable

import numpy as np

from tradutor.audio_util import Audio, aplicar_volume, reamostrar
from tradutor.dispositivos import Dispositivo


class ReprodutorDuplo:
    def __init__(self, disp_cable: Dispositivo, disp_fone: Dispositivo, volume_cable: float, volume_fone: float):
        self._saidas = [(disp_cable, volume_cable), (disp_fone, volume_fone)]

    @staticmethod
    def _preparar(audio: Audio, disp: Dispositivo, volume: float) -> tuple[np.ndarray, int]:
        a = reamostrar(audio, disp.taxa_padrao)
        mono = aplicar_volume(a.amostras, volume)
        canais = min(2, disp.saidas)
        return np.repeat(mono[:, None], canais, axis=1), canais

    def tocar(self, audio: Audio, ao_iniciar: Callable[[], None] | None = None) -> None:
        import sounddevice as sd

        trabalhos = []
        for disp, volume in self._saidas:
            dados, canais = self._preparar(audio, disp, volume)
            stream = sd.OutputStream(
                device=disp.indice, samplerate=disp.taxa_padrao, channels=canais, dtype="float32", latency="low"
            )
            trabalhos.append((stream, dados))
        erros: list[BaseException] = []

        def escrever(stream, dados):
            try:
                stream.write(dados)
            except BaseException as e:  # noqa: BLE001 - repassado abaixo
                erros.append(e)

        try:
            for stream, _ in trabalhos:
                stream.start()
            if ao_iniciar:
                ao_iniciar()
            threads = [threading.Thread(target=escrever, args=t, daemon=True) for t in trabalhos]
            for t in threads:
                t.start()
            for t in threads:
                t.join()
        finally:
            for stream, _ in trabalhos:
                stream.close()
        if erros:
            raise erros[0]


class ReprodutorMudo:
    """Para o modo --sem-audio: não toca nada, só marca o início."""

    def tocar(self, audio: Audio, ao_iniciar: Callable[[], None] | None = None) -> None:
        if ao_iniciar:
            ao_iniciar()


class FilaReproducao:
    def __init__(self, reprodutor, ao_erro: Callable[[Exception], None] | None = None):
        self._reprodutor = reprodutor
        self._ao_erro = ao_erro
        self._fila: queue.Queue = queue.Queue()
        self._thread = threading.Thread(target=self._trabalhar, daemon=True)
        self._thread.start()

    def _trabalhar(self) -> None:
        while True:
            item = self._fila.get()
            try:
                if item is None:
                    return
                audio, ao_iniciar = item
                try:
                    self._reprodutor.tocar(audio, ao_iniciar)
                except Exception as e:  # noqa: BLE001 - a fila não pode parar
                    if self._ao_erro:
                        self._ao_erro(e)
            finally:
                self._fila.task_done()

    def enfileirar(self, audio: Audio, ao_iniciar: Callable[[], None] | None = None) -> None:
        self._fila.put((audio, ao_iniciar))

    def aguardar(self) -> None:
        self._fila.join()

    def parar(self) -> None:
        self._fila.put(None)
        self._thread.join(timeout=5)
