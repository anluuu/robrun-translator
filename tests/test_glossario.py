from pathlib import Path

from tradutor.glossario import Glossario, carregar_glossario

RAIZ = Path(__file__).resolve().parent.parent


def test_aplica_mais_longo_primeiro():
    g = Glossario({"rusha": "push", "rusha agora": "push now"})
    assert g.aplicar_pt("Rusha agora!") == "push now!"


def test_respeita_fronteira():
    assert Glossario({"cura": "heal"}).aplicar_pt("procura ele") == "procura ele"


def test_ignora_maiusculas():
    assert Glossario({"flanqueia": "flank"}).aplicar_pt("FLANQUEIA ele") == "flank ele"


def test_termo_com_acento():
    assert Glossario({"tá low": "he's one shot"}).aplicar_pt("Ele tá low, vai") == "Ele he's one shot, vai"


def test_dica_vazia():
    assert Glossario({}).dica_en() is None


def test_dica_sem_repetir():
    assert Glossario({"rusha": "push", "rushar": "push"}).dica_en() == "Gaming callouts: push"


def test_carrega_glossario_do_repo():
    assert carregar_glossario(RAIZ / "glossario.toml").aplicar_pt("tá low") == "he's one shot"
