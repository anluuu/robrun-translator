from pathlib import Path

import numpy as np
import pytest
import soundfile as sf

from tradutor.audio_util import Audio

FIXTURES = Path(__file__).resolve().parent / "fixtures"


def ler_fixture(nome: str) -> Audio:
    dados, taxa = sf.read(FIXTURES / nome, dtype="float32")
    return Audio(np.asarray(dados, np.float32), taxa)


@pytest.fixture(scope="module")
def rec():
    from tradutor.cuda_dlls import preparar_cuda

    preparar_cuda()
    from tradutor.reconhecimento import Reconhecedor

    return Reconhecedor("large-v3", "int8_float16", 1)


@pytest.mark.gpu
def test_traduz_para_ingles(rec):
    r = rec.traduzir(ler_fixture("pt_curta.wav"), None)
    assert "enemy" in r.texto.lower() and "left" in r.texto.lower()


@pytest.mark.gpu
def test_transcreve_portugues(rec):
    r = rec.transcrever(ler_fixture("pt_curta.wav"), None)
    assert "inimigo" in r.texto.lower()


@pytest.mark.gpu
def test_silencio_tem_prob_alta_ou_texto_vazio(rec):
    r = rec.traduzir(ler_fixture("silencio.wav"), None)
    assert r.texto == "" or r.prob_sem_fala >= 0.6


@pytest.mark.gpu
def test_aceita_audio_48k(rec):
    a = ler_fixture("pt_curta.wav")
    from tradutor.audio_util import reamostrar

    r = rec.transcrever(reamostrar(a, 48000), None)
    assert "inimigo" in r.texto.lower()
