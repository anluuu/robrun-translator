import os

from tradutor.foco import jogo_em_foco, processos_por_nome


def test_jogo_em_foco_compara_nome_sem_maiusculas():
    assert jogo_em_foco(10, {10: "ROB RUN.exe", 20: "Discord.exe"}, "rob run.exe")


def test_outra_janela_em_foco():
    assert not jogo_em_foco(20, {10: "ROB RUN.exe", 20: "Discord.exe"}, "ROB RUN.exe")


def test_sem_janela_em_foco():
    assert not jogo_em_foco(None, {10: "ROB RUN.exe"}, "ROB RUN.exe")


def test_lista_de_processos_inclui_este_python():
    nomes = processos_por_nome()
    assert nomes.get(os.getpid(), "").lower().startswith("python")
