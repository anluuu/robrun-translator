import numpy as np

from tradutor.dispositivos import Dispositivo
from tradutor.gravador import Gravador


def test_gravador_corta_no_maximo():
    g = Gravador(Dispositivo(0, "x", "MME", 1, 0, 16000), duracao_maxima_s=1.0)
    g._gravando = True
    for _ in range(30):
        g._receber_bloco(np.ones((1600, 1), np.float32))  # 3s no total
    a = g.parar()
    assert a.taxa == 16000
    assert abs(a.duracao_s - 1.0) < 0.01


def test_gravador_reamostra_para_16k():
    g = Gravador(Dispositivo(0, "x", "MME", 1, 0, 48000), duracao_maxima_s=20)
    g._gravando = True
    g._receber_bloco(np.zeros((48000, 1), np.float32))
    a = g.parar()
    assert a.taxa == 16000 and abs(a.duracao_s - 1.0) < 0.01


def test_bloco_fora_da_gravacao_ignorado():
    g = Gravador(Dispositivo(0, "x", "MME", 1, 0, 16000), duracao_maxima_s=20)
    g._receber_bloco(np.ones((1600, 1), np.float32))
    g._gravando = True
    a = g.parar()
    assert a.duracao_s == 0.0
