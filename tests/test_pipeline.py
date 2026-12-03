import threading
import time
from dataclasses import replace
from pathlib import Path

import numpy as np

from tradutor.audio_util import Audio
from tradutor.config import carregar_config
from tradutor.pipeline import Notificacao, Pipeline
from tradutor.traducao import ResultadoTraducao

RAIZ = Path(__file__).resolve().parent.parent
CONFIG = carregar_config(RAIZ / "config.toml")


def audio(segundos: float, marca: float = 0.0) -> Audio:
    amostras = np.full(int(16000 * segundos), marca, np.float32)
    return Audio(amostras, 16000)


class TradutorFalso:
    def __init__(self, en="One enemy left", pt=None, prob=0.0, atraso=0.0, falhar_primeira=False):
        self.en, self.pt, self.prob, self.atraso = en, pt, prob, atraso
        self.falhar_primeira = falhar_primeira
        self.chamadas: list[Audio] = []

    def traduzir(self, a: Audio) -> ResultadoTraducao:
        self.chamadas.append(a)
        if self.falhar_primeira and len(self.chamadas) == 1:
            raise RuntimeError("falhou")
        if self.atraso:
            time.sleep(self.atraso)
        en = self.en if self.en is not None else f"frase {a.amostras[0]:.0f}"
        reconhecido = self.pt if self.pt is not None else en
        return ResultadoTraducao(pt=self.pt, en=en, texto_reconhecido=reconhecido, prob_sem_fala=self.prob)


class SintetizadorFalso:
    def __init__(self):
        self.textos: list[str] = []

    def sintetizar(self, texto: str, lang: str = "en-us", voz=None) -> Audio:
        self.textos.append(texto)
        return audio(0.1)


class FilaFalsa:
    def __init__(self):
        self.recebidos = []

    def enfileirar(self, a, ao_iniciar=None, ao_terminar=None):
        self.recebidos.append(a)
        if ao_iniciar:
            ao_iniciar()
        if ao_terminar:
            ao_terminar()

    def aguardar(self):
        pass

    def parar(self):
        pass


def montar(tradutores, relogio=lambda: 10.8, modo=1):
    notificacoes: list[Notificacao] = []
    trava = threading.Lock()

    def notificar(n):
        with trava:
            notificacoes.append(n)

    sint = SintetizadorFalso()
    fila = FilaFalsa()
    p = Pipeline(tradutores, sint, fila, replace(CONFIG, modo=modo), notificar, relogio=relogio)
    return p, notificacoes, sint, fila


def test_gravacao_curta_e_ignorada_sem_chamar_tradutor():
    t = TradutorFalso()
    p, notas, _, fila = montar({1: t, 3: t})
    p.processar(audio(0.2), 10.0)
    p.aguardar()
    p.parar()
    assert notas == [Notificacao("ignorado", motivo="curto"), Notificacao("pronto")]
    assert t.chamadas == [] and fila.recebidos == []


def test_fluxo_feliz_notifica_traduzindo_e_falando_com_latencia():
    t = TradutorFalso(en="One enemy left")
    p, notas, sint, fila = montar({1: t, 3: t})
    p.processar(audio(1.0), 10.0)
    p.aguardar()
    p.parar()
    assert notas == [
        Notificacao("traduzindo"),
        Notificacao("falando", pt=None, en="One enemy left", latencia_ms=800),
        Notificacao("pronto"),
    ]
    assert sint.textos == ["One enemy left"] and len(fila.recebidos) == 1


def test_frase_longa_toca_por_trechos_e_notifica_falando_uma_vez():
    t = TradutorFalso(en="Watch out, there are two guys hiding. Wait for me to get there!")
    p, notas, sint, fila = montar({1: t, 3: t})
    p.processar(audio(1.0), 10.0)
    p.aguardar()
    p.parar()
    assert sint.textos == ["Watch out, there are two guys hiding.", "Wait for me to get there!"]
    assert len(fila.recebidos) == 2
    falando = [n for n in notas if n.estado == "falando"]
    assert falando == [
        Notificacao("falando", en="Watch out, there are two guys hiding. Wait for me to get there!", latencia_ms=800)
    ]


def test_alucinacao_nao_toca():
    t = TradutorFalso(en="Thanks for watching")
    p, notas, sint, fila = montar({1: t, 3: t})
    p.processar(audio(1.0), 10.0)
    p.aguardar()
    p.parar()
    assert notas[-2:] == [Notificacao("ignorado", en="Thanks for watching", motivo="alucinacao"), Notificacao("pronto")]
    assert sint.textos == [] and fila.recebidos == []


def test_frases_saem_em_ordem():
    t = TradutorFalso(en=None, atraso=0.05)
    p, notas, sint, _ = montar({1: t, 3: t})
    for marca in (1.0, 2.0, 3.0):
        p.processar(audio(1.0, marca), 10.0)
    p.aguardar()
    p.parar()
    assert sint.textos == ["frase 1", "frase 2", "frase 3"]
    assert [n.estado for n in notas].count("pronto") == 1 and notas[-1] == Notificacao("pronto")


def test_modo_capturado_no_momento_do_soltar():
    t1, t3 = TradutorFalso(atraso=0.05), TradutorFalso(atraso=0.05)
    p, _, _, _ = montar({1: t1, 3: t3}, modo=1)
    p.processar(audio(1.0), 10.0)
    p.modo = 3
    p.aguardar()
    p.parar()
    assert len(t1.chamadas) == 1 and t3.chamadas == []


def test_erro_no_tradutor_nao_mata_worker():
    t = TradutorFalso(falhar_primeira=True)
    p, notas, _, _ = montar({1: t, 3: t})
    p.processar(audio(1.0), 10.0)
    p.processar(audio(1.0), 10.0)
    p.aguardar()
    p.parar()
    assert Notificacao("erro", motivo="falhou") in notas
    assert [n.estado for n in notas][-2:] == ["falando", "pronto"]


def test_traducao_vazia_e_ignorada_e_volta_ao_pronto():
    t = TradutorFalso(en="", pt="algo em portugues")
    p, notas, sint, fila = montar({1: t, 3: t})
    p.processar(audio(1.0), 10.0)
    p.aguardar()
    p.parar()
    assert notas[-2:] == [Notificacao("ignorado", pt="algo em portugues", en="", motivo="vazio"), Notificacao("pronto")]
    assert sint.textos == [] and fila.recebidos == []