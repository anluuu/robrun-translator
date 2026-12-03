from tradutor.janela import EstadoTela
from tradutor.pipeline import Notificacao


def test_gravando_tem_prioridade_sobre_eventos_de_frase_anterior():
    e = EstadoTela()
    e.gravando(True)
    e.aplicar(Notificacao("falando", en="previous phrase"))
    assert e.rotulo == "gravando"
    e.aplicar(Notificacao("pronto"))
    assert e.rotulo == "gravando"


def test_ao_soltar_mostra_o_ultimo_evento():
    e = EstadoTela()
    e.gravando(True)
    e.aplicar(Notificacao("falando", en="previous phrase"))
    e.gravando(False)
    assert e.rotulo == "falando"


def test_comeca_pronto():
    assert EstadoTela().rotulo == "pronto"
