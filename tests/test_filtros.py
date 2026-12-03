from tradutor.filtros import curto_demais, motivo_descarte


def test_curto():
    assert curto_demais(0.39, 0.4)
    assert not curto_demais(0.4, 0.4)


def test_vazio():
    assert motivo_descarte("  ", 0.0, 0.6) == "vazio"


def test_so_pontuacao_e_vazio():
    assert motivo_descarte(" ... ", 0.0, 0.6) == "vazio"


def test_sem_fala():
    assert motivo_descarte("go left", 0.7, 0.6) == "sem_fala"


def test_alucinacao_sempre_descartada():
    assert motivo_descarte("Thanks for watching!", 0.0, 0.6) == "alucinacao"
    assert motivo_descarte("Legendas pela comunidade Amara.org", 0.0, 0.6) == "alucinacao"
    assert motivo_descarte("Subtitles by the Amara.org community", 0.0, 0.6) == "alucinacao"


def test_obrigado_real_passa():
    assert motivo_descarte("Thank you.", 0.1, 0.6) is None


def test_obrigado_suspeito():
    assert motivo_descarte("Thank you.", 0.35, 0.6) == "alucinacao"


def test_frase_normal_passa():
    assert motivo_descarte("One enemy on the left.", 0.05, 0.6) is None
