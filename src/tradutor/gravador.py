"""Grava o microfone enquanto a tecla está segurada."""

import threading

import numpy as np

from tradutor.audio_util import Audio, reamostrar
from tradutor.dispositivos import Dispositivo

TAXA_SAIDA = 16000


class Gravador:
    """O stream fica aberto o tempo todo; só acumula entre iniciar() e parar()."""

    def __init__(self, disp_entrada: Dispositivo, duracao_maxima_s: float):
        self._disp = disp_entrada
        self._max_amostras = int(duracao_maxima_s * disp_entrada.taxa_padrao)
        self._blocos: list[np.ndarray] = []
        self._total = 0
        self._gravando = False
        self._trava = threading.Lock()
        self._stream = None

    def abrir(self) -> None:
        import sounddevice as sd

        self._stream = sd.InputStream(
            device=self._disp.indice,
            samplerate=self._disp.taxa_padrao,
            channels=min(2, self._disp.entradas),
            dtype="float32",
            latency="low",
            callback=lambda dados, _n, _t, _s: self._receber_bloco(dados),
        )
        self._stream.start()

    def fechar(self) -> None:
        if self._stream is not None:
            self._stream.close()
            self._stream = None

    def _receber_bloco(self, bloco: np.ndarray) -> None:
        with self._trava:
            if not self._gravando or self._total >= self._max_amostras:
                return
            mono = bloco.mean(axis=1) if bloco.ndim == 2 else bloco
            mono = mono[: self._max_amostras - self._total].astype(np.float32, copy=True)
            self._blocos.append(mono)
            self._total += len(mono)

    def iniciar(self) -> None:
        with self._trava:
            self._blocos, self._total = [], 0
            self._gravando = True

    def parar_depois(self, cauda_s: float, entregar) -> None:
        """Continua gravando por `cauda_s` (para não cortar a última sílaba) e entrega o áudio.

        Não bloqueia: roda num timer, porque o callback do teclado precisa voltar rápido.
        """
        t = threading.Timer(cauda_s, lambda: entregar(self.parar()))
        t.daemon = True
        t.start()

    def parar(self) -> Audio:
        with self._trava:
            self._gravando = False
            amostras = np.concatenate(self._blocos) if self._blocos else np.zeros(0, np.float32)
            self._blocos, self._total = [], 0
        return reamostrar(Audio(amostras, self._disp.taxa_padrao), TAXA_SAIDA)
