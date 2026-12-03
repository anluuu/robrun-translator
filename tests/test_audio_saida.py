import threading
import time

import numpy as np

from tradutor.audio_saida import BufferDeSaida, FilaReproducao, ReprodutorDuplo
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


def test_fila_chama_ao_terminar_mesmo_com_erro():
    class Quebrado(ReprodutorFalso):
        def tocar(self, audio, ao_iniciar=None):
            raise OSError("dispositivo sumiu")

    terminados = []
    fila = FilaReproducao(Quebrado())
    fila.enfileirar(Audio(np.zeros(10, np.float32), 16000), None, lambda: terminados.append(1))
    fila.aguardar()
    assert terminados == [1]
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


# --- BufferDeSaida: alimenta o callback do stream sem cortar o fim do áudio ---


def test_buffer_entrega_atravessando_blocos_e_completa_com_silencio():
    b = BufferDeSaida()
    b.adicionar(np.array([1, 2, 3], np.float32))
    b.adicionar(np.array([4, 5], np.float32))
    assert b.preencher(4).tolist() == [1, 2, 3, 4]
    assert b.preencher(3).tolist() == [5, 0, 0]
    assert b.preencher(2).tolist() == [0, 0]


def test_buffer_avisa_quando_esvazia():
    b = BufferDeSaida()
    b.adicionar(np.ones(5, np.float32))
    assert not b.aguardar_vazio(timeout=0.01)
    b.preencher(3)
    assert not b.aguardar_vazio(timeout=0.01)
    b.preencher(3)
    assert b.aguardar_vazio(timeout=0.01)


def test_buffer_vazio_desde_o_inicio_nao_bloqueia():
    assert BufferDeSaida().aguardar_vazio(timeout=0.01)


# --- ReprodutorDuplo: o fone falhar não pode calar o jogo ---


class SaidaFalsa:
    def __init__(self, falhar=False):
        self.falhar = falhar
        self.recebidos: list[Audio] = []

    def adicionar(self, audio: Audio) -> None:
        if self.falhar:
            raise OSError("fone desconectado")
        self.recebidos.append(audio)

    def aguardar_vazio(self, timeout: float) -> bool:
        return True


def test_reprodutor_toca_nos_dois_e_chama_ao_iniciar():
    cable, fone = SaidaFalsa(), SaidaFalsa()
    inicios = []
    r = ReprodutorDuplo(cable, fone)
    a = Audio(np.ones(100, np.float32), 24000)
    r.tocar(a, lambda: inicios.append(1))
    assert cable.recebidos == [a] and fone.recebidos == [a] and inicios == [1]


def test_fone_falhando_nao_cala_o_cable():
    cable, fone = SaidaFalsa(), SaidaFalsa(falhar=True)
    avisos = []
    r = ReprodutorDuplo(cable, fone, ao_aviso=avisos.append)
    r.tocar(Audio(np.ones(100, np.float32), 24000))
    assert len(cable.recebidos) == 1
    assert len(avisos) == 1 and "fone" in avisos[0]


def test_sem_fone_toca_so_no_cable():
    cable = SaidaFalsa()
    r = ReprodutorDuplo(cable, None)
    r.tocar(Audio(np.ones(100, np.float32), 24000))
    assert len(cable.recebidos) == 1
