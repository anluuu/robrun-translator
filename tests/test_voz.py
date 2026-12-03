from pathlib import Path

import numpy as np
import pytest

from tradutor.config import carregar_config

RAIZ = Path(__file__).resolve().parent.parent


def test_divide_em_frases_e_virgulas():
    from tradutor.voz import dividir_trechos

    assert dividir_trechos("Watch out, there are two guys hiding. Wait for me!") == [
        "Watch out, there are two guys hiding.",
        "Wait for me!",
    ]


def test_divide_na_virgula_quando_os_dois_lados_tem_3_palavras():
    from tradutor.voz import dividir_trechos

    assert dividir_trechos("He's low on health, let's push right now") == [
        "He's low on health,",
        "let's push right now",
    ]


def test_trecho_curto_junta_com_o_seguinte():
    from tradutor.voz import dividir_trechos

    assert dividir_trechos("Okay, go left now.") == ["Okay, go left now."]


def test_texto_sem_pontuacao_vira_um_trecho():
    from tradutor.voz import dividir_trechos

    assert dividir_trechos("one enemy left") == ["one enemy left"]


@pytest.fixture(scope="module")
def sintetizador():
    from tradutor.voz import Sintetizador

    c = carregar_config(RAIZ / "config.toml")
    return Sintetizador(c.arquivo_kokoro, c.arquivo_vozes, c.voz, c.velocidade, dispositivo="cuda")


@pytest.mark.gpu
def test_voz_roda_na_gpu(sintetizador):
    assert sintetizador.provedores[0] == "CUDAExecutionProvider"


@pytest.mark.gpu
def test_voz_na_cpu_quando_pedido():
    from tradutor.voz import Sintetizador

    c = carregar_config(RAIZ / "config.toml")
    s = Sintetizador(c.arquivo_kokoro, c.arquivo_vozes, c.voz, c.velocidade, dispositivo="cpu")
    assert s.provedores == ["CPUExecutionProvider"]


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
