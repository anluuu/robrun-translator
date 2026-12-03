import numpy as np

from tradutor.audio_util import Audio, aplicar_volume, reamostrar


def test_reamostrar_muda_taxa_e_duracao_mantem():
    a = Audio(np.zeros(24000, np.float32), 24000)
    b = reamostrar(a, 48000)
    assert b.taxa == 48000
    assert abs(b.duracao_s - 1.0) < 0.01
    assert b.amostras.dtype == np.float32


def test_reamostrar_mesma_taxa_retorna_mesmo_objeto():
    a = Audio(np.zeros(100, np.float32), 16000)
    assert reamostrar(a, 16000) is a


def test_volume_faz_clip():
    assert aplicar_volume(np.array([0.8, -0.8], np.float32), 2.0).tolist() == [1.0, -1.0]


def test_volume_reduz():
    out = aplicar_volume(np.array([0.5], np.float32), 0.3)
    assert abs(float(out[0]) - 0.15) < 1e-6
