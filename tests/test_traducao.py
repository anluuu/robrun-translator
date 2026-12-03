from pathlib import Path

import numpy as np
import pytest

from tradutor.audio_util import Audio
from tradutor.glossario import Glossario
from tradutor.reconhecimento import ResultadoAsr
from tradutor.traducao import TradutorDireto, TradutorMarian

AUDIO = Audio(np.zeros(16000, np.float32), 16000)


class RecFalso:
    def __init__(self, texto, prob=0.0):
        self.texto, self.prob, self.chamadas = texto, prob, []

    def traduzir(self, audio, dica):
        self.chamadas.append(("traduzir", dica))
        return ResultadoAsr(self.texto, self.prob)

    def transcrever(self, audio, dica):
        self.chamadas.append(("transcrever", dica))
        return ResultadoAsr(self.texto, self.prob)


class MarianFalso:
    def __init__(self):
        self.chamadas = []

    def traduzir_texto(self, t):
        self.chamadas.append(t)
        return f"EN[{t}]"


def test_direto_passa_dica_e_nao_tem_pt():
    rec = RecFalso("Push now", prob=0.1)
    r = TradutorDireto(rec, Glossario({"rusha": "push"})).traduzir(AUDIO)
    assert r.pt is None and r.en == "Push now" and r.texto_reconhecido == "Push now"
    assert r.prob_sem_fala == 0.1
    assert rec.chamadas == [("traduzir", "Gaming callouts: push")]


def test_marian_aplica_glossario_antes():
    rec = RecFalso("Rusha agora")
    r = TradutorMarian(rec, Glossario({"rusha": "push"}), MarianFalso()).traduzir(AUDIO)
    assert r.pt == "push agora" and r.en == "EN[push agora]" and r.texto_reconhecido == "Rusha agora"
    assert rec.chamadas == [("transcrever", None)]


def test_marian_texto_vazio_nao_traduz():
    m = MarianFalso()
    r = TradutorMarian(RecFalso(""), Glossario({}), m).traduzir(AUDIO)
    assert r.en == "" and m.chamadas == []


@pytest.fixture(scope="module")
def marian():
    from tradutor.config import carregar_config
    from tradutor.traducao import MotorMarian

    c = carregar_config(Path(__file__).resolve().parent.parent / "config.toml")
    return MotorMarian(c.pasta_marian)


@pytest.mark.gpu
def test_motor_marian_real(marian):
    assert "enemy" in marian.traduzir_texto("Tem um inimigo na esquerda.").lower()


@pytest.mark.gpu
def test_motor_marian_preserva_termo_em_ingles(marian):
    assert "push" in marian.traduzir_texto("Vamos push agora pela direita.").lower()
