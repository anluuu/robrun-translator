from pathlib import Path

import numpy as np
import pytest

from tradutor.config import carregar_config

RAIZ = Path(__file__).resolve().parent.parent


@pytest.fixture(scope="module")
def sintetizador():
    from tradutor.voz import Sintetizador

    c = carregar_config(RAIZ / "config.toml")
    return Sintetizador(c.arquivo_kokoro, c.arquivo_vozes, c.voz, c.velocidade)


@pytest.mark.gpu  # "gpu" = precisa de modelos baixados; o Kokoro roda na CPU
def test_sintetiza_ingles(sintetizador):
    a = sintetizador.sintetizar("One enemy on the left.")
    assert a.taxa == 24000
    assert 0.5 < a.duracao_s < 5
    assert np.abs(a.amostras).max() > 0.05
    assert a.amostras.dtype == np.float32


@pytest.mark.gpu
def test_sintetiza_portugues_com_outra_voz(sintetizador):
    a = sintetizador.sintetizar("Tem um inimigo na esquerda.", lang="pt-br", voz="pm_alex")
    assert a.duracao_s > 0.5
