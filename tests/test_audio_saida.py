import threading
import time

import numpy as np

from tradutor.audio_saida import FilaReproducao
from tradutor.audio_util import Audio


class ReprodutorFalso:
    def __init__(self):
        self.tocados: list[float] = []
        self.iniciados = 0
        self.trava = threading.Lock()

    def tocar(self, audio: Audio, ao_iniciar=None) -> None:
        if ao_iniciar:
            ao_iniciar()
        time.sleep(0.02)
        with self.trava:
            self.tocados.append(float(audio.amostras[0]))


def test_fila_toca_em_ordem_e_aguardar_espera():
    r = ReprodutorFalso()
    fila = FilaReproducao(r)
    inicios = []
    for marca in (1.0, 2.0, 3.0):
        fila.enfileirar(Audio(np.full(10, marca, np.float32), 16000), lambda m=marca: inicios.append(m))
    fila.aguardar()
    assert r.tocados == [1.0, 2.0, 3.0]
    assert inicios == [1.0, 2.0, 3.0]
    fila.parar()


def test_erro_ao_tocar_nao_trava_fila():
    class Quebrado(ReprodutorFalso):
        def tocar(self, audio, ao_iniciar=None):
            if float(audio.amostras[0]) == 1.0:
                raise OSError("dispositivo sumiu")
            super().tocar(audio, ao_iniciar)

    r = Quebrado()
    fila = FilaReproducao(r)
    fila.enfileirar(Audio(np.full(10, 1.0, np.float32), 16000), None)
    fila.enfileirar(Audio(np.full(10, 2.0, np.float32), 16000), None)
    fila.aguardar()
    assert r.tocados == [2.0]
    fila.parar()
