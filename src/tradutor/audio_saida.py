"""Reprodução no CABLE (jogo) e no fone, com fila FIFO.

Cada dispositivo tem um stream que fica aberto a sessão toda e é alimentado por um buffer:
assim o fim de um trecho nunca é cortado e não há buracos entre trechos.
"""

import collections
import queue
import threading
from typing import Callable

import numpy as np

from tradutor.audio_util import Audio, aplicar_volume, reamostrar
from tradutor.dispositivos import Dispositivo


class BufferDeSaida:
    """Fila de amostras mono consumida pelo callback do stream (preenche com silêncio)."""

    def __init__(self):
        self._blocos: collections.deque[np.ndarray] = collections.deque()
        self._trava = threading.Lock()
        self._vazio = threading.Event()
        self._vazio.set()

    def adicionar(self, amostras: np.ndarray) -> None:
        if len(amostras) == 0:
            return
        with self._trava:
            self._blocos.append(np.asarray(amostras, np.float32))
            self._vazio.clear()

    def preencher(self, n: int) -> np.ndarray:
        saida = np.zeros(n, np.float32)
        with self._trava:
            pos = 0
            while pos < n and self._blocos:
                bloco = self._blocos[0]
                k = min(n - pos, len(bloco))
                saida[pos:pos + k] = bloco[:k]
                pos += k
                if k == len(bloco):
                    self._blocos.popleft()
                else:
                    self._blocos[0] = bloco[k:]
            if not self._blocos:
                self._vazio.set()
        return saida

    def aguardar_vazio(self, timeout: float) -> bool:
        return self._vazio.wait(timeout)


class SaidaContinua:
    """Um dispositivo de saída com stream permanente."""

    def __init__(self, disp: Dispositivo, volume: float):
        import sounddevice as sd

        self.disp = disp
        self._volume = volume
        self._buffer = BufferDeSaida()
        self._canais = min(2, disp.saidas)

        def callback(outdata, frames, _tempo, _status):
            outdata[:] = self._buffer.preencher(frames)[:, None]

        self._stream = sd.OutputStream(
            device=disp.indice, samplerate=disp.taxa_padrao, channels=self._canais,
            dtype="float32", latency="low", callback=callback,
        )
        self._stream.start()

    def adicionar(self, audio: Audio) -> None:
        if not self._stream.active:
            raise OSError(f"o dispositivo '{self.disp.nome}' parou de responder")
        a = reamostrar(audio, self.disp.taxa_padrao)
        self._buffer.adicionar(aplicar_volume(a.amostras, self._volume))

    def aguardar_vazio(self, timeout: float) -> bool:
        return self._buffer.aguardar_vazio(timeout)

    def fechar(self) -> None:
        self._stream.close()


class ReprodutorDuplo:
    """Toca no CABLE (obrigatório) e no fone (opcional: se falhar, só avisa)."""

    def __init__(self, cable, fone, ao_aviso: Callable[[str], None] | None = None):
        self._cable = cable
        self._fone = fone
        self._ao_aviso = ao_aviso
        self._fone_avisado = False

    def _avisar(self, texto: str) -> None:
        if self._ao_aviso and not self._fone_avisado:
            self._ao_aviso(texto)
        self._fone_avisado = True

    def tocar(self, audio: Audio, ao_iniciar: Callable[[], None] | None = None) -> None:
        self._cable.adicionar(audio)
        if self._fone is not None:
            try:
                self._fone.adicionar(audio)
                self._fone_avisado = False
            except Exception as e:  # noqa: BLE001 - o fone é só o retorno
                self._avisar(f"fone sem som ({e}); o jogo continua recebendo")
        if ao_iniciar:
            ao_iniciar()
        self._cable.aguardar_vazio(timeout=audio.duracao_s + 2.0)

    def fechar(self) -> None:
        for s in (self._cable, self._fone):
            if s is not None:
                s.fechar()


def abrir_reprodutor(disp_cable: Dispositivo, disp_fone: Dispositivo, volume_cable: float, volume_fone: float,
                     ao_aviso: Callable[[str], None] | None = None) -> ReprodutorDuplo:
    cable = SaidaContinua(disp_cable, volume_cable)  # sem o CABLE não há o que fazer: deixa o erro subir
    try:
        fone = SaidaContinua(disp_fone, volume_fone)
    except Exception as e:  # noqa: BLE001
        fone = None
        if ao_aviso:
            ao_aviso(f"não consegui abrir o fone '{disp_fone.nome}' ({e}); o jogo continua recebendo")
    return ReprodutorDuplo(cable, fone, ao_aviso)


class ReprodutorMudo:
    """Para o modo --sem-audio: não toca nada, só marca o início."""

    def tocar(self, audio: Audio, ao_iniciar: Callable[[], None] | None = None) -> None:
        if ao_iniciar:
            ao_iniciar()

    def fechar(self) -> None:
        pass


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
                audio, ao_iniciar, ao_terminar = item
                try:
                    self._reprodutor.tocar(audio, ao_iniciar)
                except Exception as e:  # noqa: BLE001 - a fila não pode parar
                    if self._ao_erro:
                        self._ao_erro(e)
                finally:
                    if ao_terminar:
                        ao_terminar()
            finally:
                self._fila.task_done()

    def enfileirar(self, audio: Audio, ao_iniciar: Callable[[], None] | None = None,
                   ao_terminar: Callable[[], None] | None = None) -> None:
        self._fila.put((audio, ao_iniciar, ao_terminar))

    def aguardar(self) -> None:
        self._fila.join()

    def parar(self) -> None:
        self._fila.put(None)
        self._thread.join(timeout=5)
